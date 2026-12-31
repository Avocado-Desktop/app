//! One background process per user: where it leaves its address, and starting it when it isn't there.
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{self, Stdio},
    sync::OnceLock,
    time::{Duration, Instant, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::{
    client::Client,
    protocol::{Command, Health},
};

/// Keeps everything in this folder instead of the usual places, so a second copy can run next to the first.
const HOME_VAR: &str = "AVOCADO_HOME";

const START_TIMEOUT: Duration = Duration::from_secs(15);
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct Paths {
    /// Address and lock of the running process.
    pub runtime: PathBuf,
    pub config: PathBuf,
    /// The listener's library.
    pub data: PathBuf,
    pub cache: PathBuf,
}
impl Paths {
    pub fn find() -> Result<Self> {
        if let Some(home) = env::var_os(HOME_VAR) {
            return Ok(Self::inside(Path::new(&home)));
        }
        let dirs = ProjectDirs::from("", "", "avocado").context("there is no home directory")?;
        Ok(Self {
            runtime: match (flatpak(), env::var_os("XDG_RUNTIME_DIR")) {
                (Some(flatpak), Some(folder)) => flatpak.runtime(Path::new(&folder)),
                _ => dirs.runtime_dir().unwrap_or(dirs.cache_dir()).to_owned(),
            },
            config: dirs.config_dir().to_owned(),
            data: dirs.data_dir().to_owned(),
            cache: dirs.cache_dir().to_owned(),
        })
    }
    pub fn inside(home: &Path) -> Self {
        Self { runtime: home.join("run"), config: home.join("config"), data: home.join("data"), cache: home.join("cache") }
    }
    pub fn profile(&self, id: &str) -> PathBuf {
        self.profile_files().join(format!("{id}.db"))
    }
    pub fn profile_files(&self) -> PathBuf {
        self.data.join("profiles")
    }
    pub fn profiles(&self) -> PathBuf {
        self.data.join("profiles.json")
    }
    /// What is remembered of a server. Profiles share it, except for those with a PIN: it would tell what was listened to.
    pub fn server(&self, id: &str, profile: Option<&str>) -> PathBuf {
        let name = profile.map_or_else(|| format!("{id}.db"), |profile| format!("{id}.{profile}.db"));
        self.servers().join(name)
    }
    pub fn servers(&self) -> PathBuf {
        self.cache.join("servers")
    }
    /// Songs and videos, by what is in their files.
    pub fn kept(&self) -> PathBuf {
        self.cache.join("cache")
    }
    /// Of the program itself.
    pub fn updates(&self) -> PathBuf {
        self.data.join("updates")
    }
    pub fn components(&self) -> PathBuf {
        self.data.join("components")
    }
    pub fn log(&self) -> PathBuf {
        self.cache.join("serve.log")
    }
    /// How a login with Google lasts: when its cookies were renewed and why, and never what they are. Goes on over restarts.
    pub fn sign_in_log(&self) -> PathBuf {
        self.cache.join("sign-in.log")
    }
    fn address(&self) -> PathBuf {
        self.runtime.join("serve.json")
    }
}

pub fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, bytes)?;
    fs::rename(temporary, path)
}

/// The window and the background process must be from the same build to understand each other.
pub fn build_id() -> String {
    // Files have no time there, either
    if let Some(flatpak) = flatpak() {
        return format!("{} {}", flatpak.id, flatpak.commit);
    }
    let program = env::current_exe();
    // Files have no time there, but each build has a folder of its own
    if let Some(program) = program.as_ref().ok().filter(|program| program.starts_with("/nix/store")) {
        return program.display().to_string();
    }
    let modified = program.and_then(fs::metadata).and_then(|file| file.modified()).ok();
    let seconds = modified.and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |time| time.as_secs());
    format!("{} {seconds}", env!("CARGO_PKG_VERSION"))
}

/// The Flatpak that this runs in.
#[derive(Debug, PartialEq)]
pub struct Flatpak {
    pub id: String,
    /// Which build of it.
    commit: String,
}
impl Flatpak {
    /// From what Flatpak writes about each sandbox.
    fn read(info: &str) -> Option<Self> {
        let value = |wanted: &str| {
            let mut pairs = info.lines().filter_map(|line| line.split_once('='));
            pairs.find_map(|(name, value)| (name.trim() == wanted).then(|| value.trim().to_owned()))
        };
        Some(Self { id: value("name")?, commit: value("app-commit").unwrap_or_default() })
    }
    /// Each start gets an empty runtime folder. Only this one in it is the same for all of them.
    fn runtime(&self, folder: &Path) -> PathBuf {
        folder.join("app").join(&self.id)
    }
}
pub fn flatpak() -> Option<&'static Flatpak> {
    static FLATPAK: OnceLock<Option<Flatpak>> = OnceLock::new();
    FLATPAK.get_or_init(|| Flatpak::read(&fs::read_to_string("/.flatpak-info").ok()?)).as_ref()
}
/// The name of the desktop entry, and of the icon.
pub fn app_id() -> &'static str {
    flatpak().map_or("avocado", |flatpak| &flatpak.id)
}

/// Another list of components than the published one, for trying it out.
pub fn components() -> Option<String> {
    env::var("AVOCADO_COMPONENTS").ok().filter(|url| !url.trim().is_empty())
}

/// A list of tools that needn't be downloaded, since they come with this build.
pub fn tools() -> Option<PathBuf> {
    env::var_os("AVOCADO_TOOLS").filter(|file| !file.is_empty()).map(PathBuf::from)
}

/// Everything is kept in a folder that the listener chose.
pub fn has_own_folder() -> bool {
    env::var_os(HOME_VAR).is_some()
}

/// Another place to look for updates, for trying them out. They have to be signed all the same.
pub fn updates() -> Option<String> {
    env::var("AVOCADO_UPDATES").ok().filter(|url| !url.trim().is_empty())
}

/// How to reach the process. Any web page can send requests to a local port, hence the token.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Address {
    pub url: String,
    pub token: String,
}
impl Address {
    pub fn read(paths: &Paths) -> Option<Self> {
        serde_json::from_slice(&fs::read(paths.address()).ok()?).ok()
    }
    /// Readable by this user only.
    pub fn write(&self, paths: &Paths) -> io::Result<()> {
        fs::create_dir_all(&paths.runtime)?;
        let path = paths.address();
        let _ = fs::remove_file(&path);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(path)?.write_all(&serde_json::to_vec(self)?)
    }
    pub fn remove(paths: &Paths) {
        let _ = fs::remove_file(paths.address());
    }
}

/// Held for as long as the process runs. None when another one holds it.
pub fn lock(paths: &Paths) -> Result<Option<fs::File>> {
    fs::create_dir_all(&paths.runtime)?;
    let file = fs::File::create(paths.runtime.join("serve.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(error)) => Err(error).context("locking"),
    }
}

async fn running(paths: &Paths) -> Option<(Client, Health)> {
    let client = Client::new(&Address::read(paths)?).ok()?;
    let health = client.health().await.ok()?;
    Some((client, health))
}

/// The running process, started or replaced if need be.
pub async fn connect(paths: &Paths) -> Result<(Client, Health)> {
    if let Some((client, health)) = running(paths).await {
        if health.build == build_id() {
            return Ok((client, health));
        }
        tracing::info!("Replacing the background process: it is from another build");
        client.send(&Command::Quit).await?;
        let since = Instant::now();
        while lock(paths)?.is_none() {
            if since.elapsed() > STOP_TIMEOUT {
                bail!("the background process that is running doesn't stop");
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    let mut child = start(paths).context("starting the background process")?;
    let since = Instant::now();
    loop {
        if let Some(found) = running(paths).await {
            return Ok(found);
        }
        // Another window may have been faster; then its process answers soon
        let ended = child.try_wait()?.is_some_and(|status| !status.success());
        if ended || since.elapsed() > START_TIMEOUT {
            bail!("the background process doesn't start; see {}", paths.log().display());
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
}

/// Where AppImageLauncher is installed, it would ask the listener about every AppImage that is started from here.
pub const NO_LAUNCHER: (&str, &str) = ("APPIMAGELAUNCHER_DISABLE", "1");

/// The AppImage that this runs from, if it does. The variables alone could come from another one that started this.
pub fn appimage() -> Option<PathBuf> {
    let (folder, file) = (env::var_os("APPDIR")?, PathBuf::from(env::var_os("APPIMAGE")?));
    let inside = env::current_exe().ok()?.starts_with(fs::canonicalize(folder).ok()?);
    (inside && file.is_file()).then_some(file)
}
/// What to start for another process of Avocado. What is inside an AppImage is only there for as long as the process that was started from it.
fn program() -> std::io::Result<process::Command> {
    let mut command = process::Command::new(appimage().map_or_else(env::current_exe, Ok)?);
    command.env(NO_LAUNCHER.0, NO_LAUNCHER.1);
    Ok(command)
}

fn start(paths: &Paths) -> Result<process::Child> {
    fs::create_dir_all(&paths.cache)?;
    let log = fs::File::create(paths.log())?;
    let mut command = program()?;
    command.arg("serve").stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log);
    // Its own group: Ctrl+C in the terminal of the window must not reach it
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    Ok(command.spawn()?)
}

/// Opens a window. `token`: lets it take the focus on Wayland.
pub fn open_window(token: Option<String>) -> Result<()> {
    let mut command = program()?;
    command.stdin(Stdio::null());
    if let Some(token) = token {
        command.env("XDG_ACTIVATION_TOKEN", token);
    }
    let mut child = command.spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_flatpak_it_runs_in() {
        let info = "[Application]\nname=moe.avocado.Avocado\nruntime=runtime/org.freedesktop.Platform/x86_64/26.08\n\n\
            [Instance]\ninstance-id=123\napp-commit=4f5e\nruntime-commit=99\n\n[Context]\nshared=network;ipc;\n";
        let flatpak = Flatpak::read(info).unwrap();
        assert_eq!(flatpak, Flatpak { id: "moe.avocado.Avocado".into(), commit: "4f5e".into() });
        assert_eq!(flatpak.runtime(Path::new("/run/user/1000")), Path::new("/run/user/1000/app/moe.avocado.Avocado"));
        assert_eq!(Flatpak::read(""), None);
    }
}
