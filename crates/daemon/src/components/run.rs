//! Runs what was installed: a program in a folder of its own, that knows nothing of the rest of the system.
use std::{collections::BTreeMap, path::PathBuf, process::Stdio, time::Duration};

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use serde_json::Value;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    time::timeout,
};

/// Far more than an answer takes.
const LARGEST_ANSWER: u64 = 1 << 20;

/// A program and its surroundings.
#[derive(Debug, Clone)]
pub struct Program {
    pub name: String,
    pub path: PathBuf,
    pub folder: PathBuf,
    pub environment: BTreeMap<String, String>,
    /// What it writes to stderr may say too much. Only lines that begin like this are for the log and the listener.
    pub only: Option<&'static str>,
}

/// Where a song is.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub url: String,
    pub mime_type: String,
    pub itag: u32,
    pub content_length: u64,
    pub duration_ms: f64,
    pub bitrate: f64,
    pub loudness_db: Option<f64>,
    pub title: Option<String>,
    pub author: Option<String>,
    pub video: Option<Box<FoundVideo>>,
    /// To send along when downloading either.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// What YouTube set meanwhile, as in `Set-Cookie`. Only for a request with a session.
    #[serde(default)]
    pub cookies: Vec<String>,
}
/// Where the picture is that goes with a song. Older components don't say.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundVideo {
    pub url: String,
    pub content_length: u64,
    pub width: u32,
    pub height: u32,
}
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Answer {
    /// The song itself can't be played, for this reason.
    Unplayable {
        unplayable: String,
    },
    Found(Found),
}

impl Program {
    /// Gives it something to read, and returns what it wrote. The request and the answer are never logged: they give access.
    pub async fn run(&self, arguments: &[String], input: &str, limit: Duration) -> Result<String> {
        let mut command = Command::new(&self.path);
        command.args(arguments).current_dir(&self.folder).env_clear().envs(&self.environment);
        // Windows programs can't open a connection without it
        command.envs(std::env::var_os("SystemRoot").map(|folder| ("SystemRoot", folder)));
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        #[cfg(unix)]
        command.process_group(0);
        let mut running = Running(command.spawn().with_context(|| format!("starting {}", self.path.display()))?);
        let (Some(mut stdin), Some(stdout), Some(stderr)) = (running.0.stdin.take(), running.0.stdout.take(), running.0.stderr.take())
        else {
            bail!("no way to talk to it")
        };
        let work = async {
            let ask = async {
                // It may answer without reading
                let _ = stdin.write_all(input.as_bytes()).await;
                drop(stdin);
            };
            let mut answer = String::new();
            let mut stdout = stdout.take(LARGEST_ANSWER);
            let hear = stdout.read_to_string(&mut answer);
            let log = async {
                let (mut lines, mut last) = (BufReader::new(stderr).lines(), None);
                while let Ok(Some(mut line)) = lines.next_line().await {
                    if let Some(prefix) = self.only {
                        let Some(fit) = line.strip_prefix(prefix) else { continue };
                        line = fit.trim().into();
                    }
                    tracing::info!("{}: {line}", self.name);
                    last = Some(line).filter(|line| !line.trim().is_empty()).or(last);
                }
                last
            };
            let ((), heard, last) = tokio::join!(ask, hear, log);
            heard?;
            let status = running.0.wait().await?;
            if !status.success() {
                bail!("{}", last.unwrap_or_else(|| format!("it ended with {status}")));
            }
            Ok(answer)
        };
        timeout(limit, work).await.map_err(|_| anyhow!("it took longer than {} s", limit.as_secs()))?
    }

    pub async fn ask(&self, arguments: &[String], request: &Value, limit: Duration) -> Result<Answer> {
        let answer = self.run(arguments, &request.to_string(), limit).await?;
        // The error would quote it
        serde_json::from_str(&answer).map_err(|_| anyhow!("it gave an answer of another shape"))
    }
}

/// Ends the program with all that it started, however this ends.
struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(group) = self.0.id().and_then(|id| rustix::process::Pid::from_raw(id.cast_signed())) {
            let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        }
    }
}
