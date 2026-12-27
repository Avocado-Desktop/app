//! One background process per user: where it leaves its address, and starting it when it isn't there.
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{self, Stdio},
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
            runtime: dirs.runtime_dir().unwrap_or(dirs.cache_dir()).to_owned(),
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
    let modified = env::current_exe().and_then(fs::metadata).and_then(|file| file.modified()).ok();
    let seconds = modified.and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |time| time.as_secs());
    format!("{} {seconds}", env!("CARGO_PKG_VERSION"))
}

/// Another list of components than the published one, for trying it out.
pub fn components() -> Option<String> {
    env::var("AVOCADO_COMPONENTS").ok().filter(|url| !url.trim().is_empty())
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

fn start(paths: &Paths) -> Result<process::Child> {
    fs::create_dir_all(&paths.cache)?;
    let log = fs::File::create(paths.log())?;
    let mut command = process::Command::new(env::current_exe()?);
    command.arg("serve").stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log);
    // Its own group: Ctrl+C in the terminal of the window must not reach it
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    Ok(command.spawn()?)
}

/// Opens a window. `token`: lets it take the focus on Wayland.
pub fn open_window(token: Option<String>) -> Result<()> {
    let mut command = process::Command::new(env::current_exe()?);
    command.stdin(Stdio::null());
    if let Some(token) = token {
        command.env("XDG_ACTIVATION_TOKEN", token);
    }
    let mut child = command.spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}
