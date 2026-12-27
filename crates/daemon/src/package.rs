//! What an AppImage has to do for itself: updates, and its place in the menu of apps. Other builds leave both to who made them.
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::{
    components::{Archive, download},
    instance::{self, NO_LAUNCHER, write_atomically},
    protocol::{PackageCommand, PackageState},
};

const LATEST: &str = "https://github.com/Avocado-Desktop/app/releases/latest/download/latest.json";
/// Belongs to the key that signs releases. Without a signature of that one, nothing is installed.
const KEY: &[u8; 32] = include_bytes!("../../../packaging/update-key.pub");
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// In seconds.
const DAY: u64 = 24 * 60 * 60;
const LOOK_AGAIN: Duration = Duration::from_secs(60 * 60);
/// For a new version to say which it is.
const TRIAL_LIMIT: Duration = Duration::from_secs(30);
const LARGEST_LIST: usize = 64 << 10;

/// Its address is signed too, so none of this can be changed on the way.
#[derive(Debug, Deserialize)]
struct Latest {
    version: String,
    files: std::collections::BTreeMap<String, Archive>,
}
/// Kept on disk.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Record {
    automatic: bool,
    in_menu: bool,
    /// Seconds since 1970.
    checked: Option<u64>,
    /// Downloaded and tried, but not in use yet.
    ready: Option<String>,
    previous: Option<String>,
    /// The listener went back from this version, so it isn't installed by itself again.
    refused: Option<String>,
}
impl Default for Record {
    fn default() -> Self {
        Self { automatic: true, in_menu: true, checked: None, ready: None, previous: None, refused: None }
    }
}
#[derive(Default)]
struct Inside {
    record: Record,
    checking: bool,
    /// In percent.
    downloading: Option<u8>,
    problem: Option<String>,
}

/// Clones are the same.
#[derive(Clone)]
pub struct Package(Arc<Inner>);
struct Inner {
    /// The file that was started. None: this isn't an AppImage.
    file: Option<PathBuf>,
    folder: PathBuf,
    latest: String,
    key: [u8; 32],
    http: Client,
    inside: Mutex<Inside>,
    state: watch::Sender<Arc<PackageState>>,
    /// Held while anything is downloaded or replaced.
    busy: tokio::sync::Mutex<()>,
}

impl Package {
    /// # Panics
    /// If the system offers no way to make TLS connections.
    pub fn open(folder: PathBuf) -> Self {
        Self::of(instance::appimage(), folder, instance::updates().unwrap_or_else(|| LATEST.into()), *KEY)
    }
    fn of(file: Option<PathBuf>, folder: PathBuf, latest: String, key: [u8; 32]) -> Self {
        let http = Client::builder().user_agent("Avocado").connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(30));
        let record = fs::read(folder.join("state.json")).ok();
        let mut record: Record = record.and_then(|json| serde_json::from_slice(&json).ok()).unwrap_or_default();
        // The listener may have replaced the file, too
        if record.ready.as_deref().is_some_and(|ready| !is_newer(ready, VERSION)) {
            record.ready = None;
        }
        if record.previous.as_deref() == Some(VERSION) {
            record.previous = None;
        }
        let this = Self(Arc::new(Inner {
            file,
            folder,
            latest,
            key,
            http: http.build().expect("TLS is available"),
            inside: Mutex::new(Inside { record, ..Inside::default() }),
            state: watch::Sender::default(),
            busy: tokio::sync::Mutex::default(),
        }));
        this.change(|_| ());
        this
    }
    /// Looks for updates from now on. Needs a tokio runtime.
    pub fn start(&self) {
        let Some(file) = &self.0.file else { return };
        self.follow_menu(file);
        let this = self.clone();
        tokio::spawn(async move {
            let mut wait = 0;
            loop {
                let due = this.inside().record.checked.is_none_or(|checked| now().saturating_sub(checked) >= wait);
                if due && this.inside().record.automatic {
                    this.update(false).await;
                }
                wait = DAY;
                tokio::time::sleep(LOOK_AGAIN).await;
            }
        });
        // AppImageLauncher takes a while to notice a new file, and one entry is enough
        let (this, file) = (self.clone(), file.clone());
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(60)).await;
            this.follow_menu(&file);
        });
    }
    pub fn state(&self) -> watch::Receiver<Arc<PackageState>> {
        self.0.state.subscribe()
    }
    pub fn obey(&self, command: PackageCommand) {
        let Some(file) = self.0.file.clone() else { return };
        let this = self.clone();
        match command {
            PackageCommand::Check => drop(tokio::spawn(async move { this.update(true).await })),
            PackageCommand::Restart => drop(tokio::spawn(async move { this.switch(&file, Self::install).await })),
            PackageCommand::GoBack => drop(tokio::spawn(async move { this.switch(&file, Self::go_back).await })),
            PackageCommand::SetAutomatic(on) => {
                self.change(|inside| inside.record.automatic = on);
                self.save();
            }
            PackageCommand::SetInMenu(on) => {
                self.change(|inside| inside.record.in_menu = on);
                self.save();
                self.follow_menu(&file);
            }
        }
    }
    /// For the end of this process: what was downloaded is used from the next start on.
    pub fn finish(&self) {
        let Some(file) = &self.0.file else { return };
        if self.inside().record.ready.is_some()
            && let Err(error) = self.install(file)
        {
            tracing::warn!("The update could not be installed: {error:#}");
        }
    }

    fn inside(&self) -> MutexGuard<'_, Inside> {
        self.0.inside.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn change(&self, change: impl FnOnce(&mut Inside)) {
        let state = {
            let mut inside = self.inside();
            change(&mut inside);
            let Inside { record, checking, downloading, problem } = &*inside;
            PackageState {
                used: self.0.file.is_some(),
                version: VERSION.into(),
                automatic: record.automatic,
                in_menu: record.in_menu,
                checking: *checking,
                checked: record.checked,
                downloading: *downloading,
                ready: record.ready.clone(),
                previous: record.previous.clone(),
                problem: problem.clone(),
            }
        };
        self.0.state.send_replace(Arc::new(state));
    }
    fn save(&self) {
        let json = serde_json::to_vec_pretty(&self.inside().record).unwrap_or_default();
        if let Err(error) = write_atomically(&self.0.folder.join("state.json"), &json) {
            tracing::warn!("What is known of updates could not be saved: {error}");
        }
    }
    fn follow_menu(&self, file: &Path) {
        let in_menu = self.inside().record.in_menu;
        let Some(data) = directories::BaseDirs::new().map(|dirs| dirs.data_local_dir().to_owned()) else { return };
        if let Err(error) = set_in_menu(&data, file, in_menu) {
            tracing::warn!("The menu of apps: {error}");
        }
    }

    fn new_file(&self) -> PathBuf {
        self.0.folder.join("new.AppImage")
    }
    fn previous_file(&self) -> PathBuf {
        self.0.folder.join("previous.AppImage")
    }

    /// Downloads a newer version, if there is one. `asked`: the listener wants it, even one that they left before.
    async fn update(&self, asked: bool) {
        let _busy = self.0.busy.lock().await;
        self.change(|inside| (inside.checking, inside.problem) = (true, None));
        let done = self.fetch(asked).await;
        self.change(|inside| {
            match done {
                Ok(ready) => {
                    inside.record.checked = Some(now());
                    inside.record.ready = ready;
                }
                Err(error) => {
                    tracing::warn!("Looking for an update: {error:#}");
                    inside.problem = Some(format!("{error}."));
                }
            }
            (inside.checking, inside.downloading) = (false, None);
        });
        self.save();
    }
    /// The version that is ready then.
    async fn fetch(&self, asked: bool) -> Result<Option<String>> {
        let Latest { version, files } = self.latest().await.context("The newest version could not be looked up")?;
        let Record { ready, refused, .. } = self.inside().record.clone();
        if !is_newer(&version, VERSION) || (!asked && refused.as_ref() == Some(&version)) {
            return Ok(None);
        }
        if ready.as_ref() == Some(&version) && self.new_file().is_file() {
            return Ok(ready);
        }
        // What is there is replaced, and no good if that fails
        self.change(|inside| inside.record.ready = None);
        let file = files.get(std::env::consts::ARCH).context("The new version isn’t there for this kind of computer")?;
        fs::create_dir_all(&self.0.folder)?;
        let part = self.0.folder.join("download");
        let fetched = async {
            let progress = |percent| self.change(|inside| inside.downloading = Some(percent));
            download(&self.0.http, file, &part, progress).await.context("The new version could not be downloaded")?;
            try_out(&part, &version).await.context("The new version doesn’t start here, so this one stays")?;
            fs::rename(&part, self.new_file())?;
            anyhow::Ok(())
        };
        let fetched = fetched.await;
        let _ = fs::remove_file(&part);
        fetched?;
        tracing::info!("Avocado {version} is ready");
        Ok(Some(version))
    }
    async fn latest(&self) -> Result<Latest> {
        let (list, signature) =
            tokio::try_join!(self.small(&self.0.latest), async { self.small(&format!("{}.sig", self.0.latest)).await })?;
        read(&list, &signature, &self.0.key)
    }
    async fn small(&self, address: &str) -> Result<Vec<u8>> {
        let mut response = self.0.http.get(address).send().await?.error_for_status()?;
        let mut all = vec![];
        while let Some(part) = response.chunk().await? {
            all.extend_from_slice(&part);
            if all.len() > LARGEST_LIST {
                bail!("it is far too large");
            }
        }
        Ok(all)
    }

    /// Puts another version in place and starts it. Its window then replaces this process, as it does with any other build.
    async fn switch(&self, file: &Path, replace: fn(&Self, &Path) -> Result<()>) {
        let _busy = self.0.busy.lock().await;
        let (this, place) = (self.clone(), file.to_owned());
        let replaced = tokio::task::spawn_blocking(move || {
            replace(&this, &place)?;
            instance::open_window(None).context("The other version could not be started")
        });
        if let Ok(Err(error)) = replaced.await {
            tracing::warn!("Switching to another version: {error:#}");
            self.change(|inside| inside.problem = Some(format!("{error}.")));
        }
    }
    fn install(&self, file: &Path) -> Result<()> {
        let ready = self.inside().record.ready.clone().context("There is no new version")?;
        copy(file, &self.previous_file()).context("This version could not be kept")?;
        self.put(&self.new_file(), file)?;
        let _ = fs::remove_file(self.new_file());
        self.change(|inside| {
            let record = &mut inside.record;
            (record.ready, record.previous, record.refused) = (None, Some(VERSION.into()), None);
        });
        self.save();
        tracing::info!("Installed Avocado {ready}");
        Ok(())
    }
    fn go_back(&self, file: &Path) -> Result<()> {
        let previous = self.inside().record.previous.clone().context("There is no version to go back to")?;
        let left = self.0.folder.join("left.AppImage");
        copy(file, &left).context("This version could not be kept")?;
        self.put(&self.previous_file(), file)?;
        fs::rename(&left, self.previous_file())?;
        self.change(|inside| {
            let record = &mut inside.record;
            // Going back twice leads to where it was
            let refused = is_newer(VERSION, &previous).then(|| VERSION.into());
            (record.ready, record.previous, record.refused) = (None, Some(VERSION.into()), refused);
        });
        self.save();
        Ok(())
    }
    fn put(&self, new: &Path, file: &Path) -> Result<()> {
        copy(new, file).with_context(|| format!("Avocado can’t replace its file, {}", file.display()))
    }
}

/// An AppImage that was only just downloaded puts itself where apps belong, and goes on from there. Returns if there is nothing to do.
pub fn settle() {
    // Whoever keeps all of it in a folder of their own keeps the program where they want, too
    let Some(file) = instance::appimage().filter(|_| !instance::has_own_folder()) else { return };
    let Some(home) = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_owned()) else { return };
    let place = match place(&file, &home.join("Applications"), VERSION) {
        Ok(None) => return,
        Ok(Some(place)) => place,
        Err(error) => return tracing::warn!("Avocado stays in {}: {error}", file.display()),
    };
    let mut command = std::process::Command::new(&place);
    command.env(NO_LAUNCHER.0, NO_LAUNCHER.1);
    #[cfg(unix)]
    {
        // Only returns if it fails
        let error = std::os::unix::process::CommandExt::exec(&mut command);
        tracing::warn!("{} could not be started: {error}", place.display());
    }
}
/// Where to go on, with a copy of `file` or something newer. None: it is in `apps` already, under any name.
fn place(file: &Path, apps: &Path, version: &str) -> io::Result<Option<PathBuf>> {
    fs::create_dir_all(apps)?;
    if fs::canonicalize(file)?.starts_with(fs::canonicalize(apps)?) {
        return Ok(None);
    }
    let place = apps.join("Avocado.AppImage");
    let is_same = || Ok::<_, io::Error>(fs::metadata(file)?.len() == fs::metadata(&place)?.len() && fs::read(file)? == fs::read(&place)?);
    // An old download doesn't undo the updates since
    if !place.exists() || !(is_same()? || version_of(&place).is_some_and(|there| is_newer(&there, version))) {
        copy(file, &place)?;
    }
    Ok(Some(place))
}
fn version_of(file: &Path) -> Option<String> {
    let answer = std::process::Command::new(file).arg("--version").env(NO_LAUNCHER.0, NO_LAUNCHER.1).stdin(Stdio::null()).output().ok()?;
    Some(String::from_utf8_lossy(&answer.stdout).split_whitespace().last()?.to_owned())
}

/// So that at any moment there is a whole file, even if this is cut short.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let folder = to.parent().unwrap_or(Path::new("."));
    let part = tempfile::NamedTempFile::new_in(folder)?.into_temp_path();
    // With its permissions
    fs::copy(from, &part)?;
    fs::File::open(&part)?.sync_all()?;
    part.persist(to)?;
    Ok(())
}
/// Whoever may have changed it, only who has the key can sign it.
fn read(list: &[u8], signature: &[u8], key: &[u8; 32]) -> Result<Latest> {
    if UnparsedPublicKey::new(&ED25519, key).verify(list, signature).is_err() {
        bail!("it isn’t signed by who makes Avocado");
    }
    Ok(serde_json::from_slice(list)?)
}
fn numbers(version: &str) -> Option<[u64; 3]> {
    let parts: Vec<_> = version.split('.').map(|part| part.parse().ok()).collect::<Option<_>>()?;
    parts.try_into().ok()
}
fn is_newer(version: &str, than: &str) -> bool {
    numbers(version).zip(numbers(than)).is_some_and(|(version, than)| version > than)
}
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}
/// Starts it, for as long as it takes to say its version.
async fn try_out(file: &Path, version: &str) -> Result<()> {
    #[cfg(unix)]
    fs::set_permissions(file, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    let mut command = tokio::process::Command::new(file);
    command.arg("--version").env(NO_LAUNCHER.0, NO_LAUNCHER.1).stdin(Stdio::null()).kill_on_drop(true);
    let answer = tokio::time::timeout(TRIAL_LIMIT, command.output()).await.context("it doesn’t answer")??;
    let said = String::from_utf8_lossy(&answer.stdout);
    if !answer.status.success() || said.split_whitespace().last() != Some(version) {
        bail!("it says {:?} {:?}", said.trim(), String::from_utf8_lossy(&answer.stderr).trim());
    }
    Ok(())
}

/// Tells our entry from one that somebody else made.
const OURS: &str = "X-Avocado-AppImage=true";

/// Something else, such as AppImageLauncher, has made an entry for it already.
fn is_listed(data: &Path, file: &Path) -> bool {
    let Ok(entries) = fs::read_dir(data.join("applications")) else { return false };
    let file = file.to_string_lossy();
    let mut texts = entries.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|it| it == "desktop"));
    texts.any(|path| {
        let text = fs::read_to_string(path).unwrap_or_default();
        !text.contains(OURS) && text.lines().any(|line| line.starts_with("Exec=") && line.contains(&*file))
    })
}
/// `data`: where the listener's own apps are listed.
fn set_in_menu(data: &Path, file: &Path, on: bool) -> io::Result<()> {
    let (entry, icon) = (data.join("applications/avocado.desktop"), data.join("icons/hicolor/scalable/apps/avocado.svg"));
    let before = fs::read_to_string(&entry).ok();
    if before.as_ref().is_some_and(|text| !text.contains(OURS)) {
        return Ok(());
    }
    if !on || is_listed(data, file) {
        if before.is_some() {
            fs::remove_file(entry)?;
            fs::remove_file(icon)?;
        }
        return Ok(());
    }
    let path = file.to_string_lossy();
    // Such a name can't be written into it
    if path.contains(char::is_control) {
        return Ok(());
    }
    let mut quoted = String::new();
    for letter in path.chars() {
        match letter {
            // Once for the command line, and once for the file
            '"' | '`' | '$' => quoted.push_str("\\\\"),
            '\\' => quoted.push_str("\\\\\\"),
            '%' => quoted.push('%'),
            _ => {}
        }
        quoted.push(letter);
    }
    let name = path.replace('\\', "\\\\");
    let text = format!(
        "[Desktop Entry]\nType=Application\nName=Avocado\nGenericName=Music Player\n\
        Comment=Plays music from YouTube Music and your own music server\nExec=\"{quoted}\"\nTryExec={name}\nIcon=avocado\n\
        Categories=AudioVideo;Audio;Player;\nStartupWMClass=avocado\n{OURS}\n"
    );
    if before.as_ref() != Some(&text) {
        write_atomically(&icon, include_bytes!("../../../assets/icon.svg"))?;
        write_atomically(&entry, text.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
    use serde_json::json;
    use sha2::{Digest, Sha256};
    use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

    use super::*;

    const OLD: &str = "#!/bin/sh\necho old\n";

    struct Trial {
        server: MockServer,
        home: tempfile::TempDir,
        pair: Ed25519KeyPair,
    }
    impl Trial {
        async fn new() -> Self {
            let trial =
                Self { server: MockServer::start().await, home: tempfile::tempdir().unwrap(), pair: Ed25519KeyPair::generate().unwrap() };
            fs::write(trial.file(), OLD).unwrap();
            fs::set_permissions(trial.file(), fs::Permissions::from_mode(0o755)).unwrap();
            trial
        }
        fn file(&self) -> PathBuf {
            self.home.path().join("Avocado.AppImage")
        }
        async fn publish(&self, version: &str, content: &str, signed_by: &Ed25519KeyPair) {
            self.server.reset().await;
            let sha256: String = Sha256::digest(content).iter().map(|byte| format!("{byte:02x}")).collect();
            let file = json!({ "url": format!("{}/file", self.server.uri()), "sha256": sha256, "size": content.len() });
            let list = json!({ "version": version, "files": { std::env::consts::ARCH: file } }).to_string();
            let signature = signed_by.sign(list.as_bytes()).as_ref().to_vec();
            for (at, bytes) in [("/latest.json", list.into_bytes()), ("/latest.json.sig", signature), ("/file", content.into())] {
                Mock::given(path(at)).respond_with(ResponseTemplate::new(200).set_body_bytes(bytes)).mount(&self.server).await;
            }
        }
        fn open(&self) -> Package {
            let key = self.pair.public_key().as_ref().try_into().unwrap();
            Package::of(Some(self.file()), self.home.path().join("updates"), format!("{}/latest.json", self.server.uri()), key)
        }
        async fn after_update(&self, asked: bool) -> PackageState {
            let package = self.open();
            package.update(asked).await;
            let state = package.state().borrow().clone();
            (*state).clone()
        }
    }
    fn says(version: &str) -> String {
        format!("#!/bin/sh\necho avocado {version}\n")
    }

    #[tokio::test]
    async fn a_newer_version_is_put_in_place_and_can_be_left() {
        let trial = Trial::new().await;
        trial.publish("99.0.0", &says("99.0.0"), &trial.pair).await;
        assert_eq!(trial.after_update(false).await.ready.as_deref(), Some("99.0.0"));
        assert_eq!(fs::read_to_string(trial.file()).unwrap(), OLD, "not before the next start");

        let package = trial.open();
        package.finish();
        assert_eq!(fs::read_to_string(trial.file()).unwrap(), says("99.0.0"));
        assert_eq!(fs::metadata(trial.file()).unwrap().permissions().mode() & 0o777, 0o755);
        assert_eq!(package.state().borrow().previous.as_deref(), Some(VERSION));
        package.go_back(&trial.file()).unwrap();
        assert_eq!(fs::read_to_string(trial.file()).unwrap(), OLD);
        assert_eq!(fs::read_to_string(package.previous_file()).unwrap(), says("99.0.0"));

        // It doesn't come back by itself
        package.change(|inside| inside.record.refused = Some("99.0.0".into()));
        package.save();
        assert_eq!(trial.after_update(false).await.ready, None);
        assert_eq!(trial.after_update(true).await.ready.as_deref(), Some("99.0.0"));
    }

    #[tokio::test]
    async fn what_is_old_forged_damaged_or_broken_is_left_alone() {
        let trial = Trial::new().await;
        trial.publish(VERSION, &says(VERSION), &trial.pair).await;
        let state = trial.after_update(true).await;
        assert!(state.ready.is_none() && state.problem.is_none() && state.checked.is_some());

        trial.publish("99.0.0", &says("99.0.0"), &Ed25519KeyPair::generate().unwrap()).await;
        assert_eq!(trial.after_update(true).await.problem.as_deref(), Some("The newest version could not be looked up."));

        trial.publish("99.0.0", "#!/bin/sh\nexit 1\n", &trial.pair).await;
        assert!(trial.after_update(true).await.problem.unwrap().contains("doesn’t start"));

        trial.publish("99.0.0", &says("99.0.0"), &trial.pair).await;
        let other = ResponseTemplate::new(200).set_body_string(says("98.0.0"));
        Mock::given(path("/file")).respond_with(other).with_priority(1).mount(&trial.server).await;
        let state = trial.after_update(true).await;
        assert!(state.ready.is_none() && state.problem.unwrap().contains("downloaded"));
        assert!(!trial.home.path().join("updates/download").exists());
    }

    #[test]
    fn versions_are_compared_by_their_numbers() {
        assert!(is_newer("0.10.0", "0.9.9") && !is_newer("0.9.9", "0.10.0") && !is_newer("1.0.0", "1.0.0"));
        assert!(!is_newer("2.0", "1.0.0") && !is_newer("next", "1.0.0"));
    }

    #[test]
    fn a_download_moves_in_but_replaces_nothing_newer() {
        let home = tempfile::tempdir().unwrap();
        let (file, apps) = (home.path().join("download"), home.path().join("Applications"));
        let write = |path: &Path, text: &str| {
            fs::write(path, text).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        };
        let there = apps.join("Avocado.AppImage");
        let content = || fs::read_to_string(&there).unwrap();
        write(&file, &says("1.0.0"));
        assert_eq!(place(&file, &apps, "1.0.0").unwrap().as_ref(), Some(&there));
        assert_eq!(content(), says("1.0.0"));
        assert_ne!(fs::metadata(&there).unwrap().permissions().mode() & 0o111, 0);
        assert_eq!(place(&there, &apps, "1.0.0").unwrap(), None);

        write(&there, &says("1.1.0"));
        assert_eq!(place(&file, &apps, "1.0.0").unwrap().as_ref(), Some(&there));
        assert_eq!(content(), says("1.1.0"));
        write(&file, &says("1.2.0"));
        place(&file, &apps, "1.2.0").unwrap();
        assert_eq!(content(), says("1.2.0"));
        // Another build of the same version, or one that doesn't start
        for other in ["#!/bin/sh\necho avocado 1.2.0 again\n", "#!/bin/sh\nexit 1\n"] {
            write(&there, other);
            place(&file, &apps, "1.2.0").unwrap();
            assert_eq!(content(), says("1.2.0"));
        }
    }

    #[test]
    fn the_menu_gets_an_entry_but_keeps_one_of_somebody_else() {
        let home = tempfile::tempdir().unwrap();
        let entry = home.path().join("applications/avocado.desktop");
        set_in_menu(home.path(), Path::new("/a b/100% $x.AppImage"), true).unwrap();
        let text = fs::read_to_string(&entry).unwrap();
        assert!(text.contains("\nExec=\"/a b/100%% \\\\$x.AppImage\"\nTryExec=/a b/100% $x.AppImage\n"), "{text}");
        assert!(home.path().join("icons/hicolor/scalable/apps/avocado.svg").exists());
        set_in_menu(home.path(), Path::new("/x"), false).unwrap();
        assert!(!entry.exists());

        set_in_menu(home.path(), Path::new("/x"), true).unwrap();
        let other = home.path().join("applications/other.desktop");
        fs::write(&other, "[Desktop Entry]\nExec=/x %U\n").unwrap();
        set_in_menu(home.path(), Path::new("/x"), true).unwrap();
        assert!(!entry.exists(), "one is enough");
        fs::remove_file(other).unwrap();

        fs::write(&entry, "[Desktop Entry]\n").unwrap();
        set_in_menu(home.path(), Path::new("/x"), true).unwrap();
        set_in_menu(home.path(), Path::new("/x"), false).unwrap();
        assert_eq!(fs::read_to_string(&entry).unwrap(), "[Desktop Entry]\n");
    }
}
