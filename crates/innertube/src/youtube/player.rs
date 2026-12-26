//! Keeps the part of YouTube's player script that signs addresses, for as long as YouTube uses that player.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use std::{fs, io};

use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tokio::task::{JoinError, spawn_blocking};

use super::decipher::{DecipherError, Reduced, Runtime, reduce};

const MAX_AGE: Duration = Duration::from_secs(6 * 60 * 60);
/// The script is megabytes long.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);
/// Raise when `Reduced` or what goes in it changes.
const FORMAT: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum PlayerError {
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    #[error("{0} answered {1}")]
    Status(&'static str, StatusCode),
    #[error("no player id in iframe_api")]
    NoId,
    #[error(transparent)]
    Decipher(#[from] DecipherError),
    #[error("reading the player script failed: {0}")]
    Task(#[from] JoinError),
}

pub struct Player {
    id: String,
    pub signature_timestamp: u32,
    pub runtime: Runtime,
}

struct Current {
    player: Arc<Player>,
    /// When YouTube last named this player; `None` to ask again.
    confirmed: Option<Instant>,
}

pub struct Players {
    http: Client,
    origin: String,
    cache: Option<PathBuf>,
    /// Locked while it is prepared, so that songs at the same time share one.
    current: Mutex<Option<Current>>,
}

impl Players {
    pub fn new(http: Client, origin: String, cache: Option<PathBuf>) -> Self {
        Self { http, origin, cache, current: Mutex::default() }
    }

    pub async fn get(&self) -> Result<Arc<Player>, PlayerError> {
        let mut current = self.current.lock().await;
        if let Some(Current { player, confirmed }) = &*current
            && confirmed.is_some_and(|at| at.elapsed() < MAX_AGE)
        {
            return Ok(player.clone());
        }
        let id = self.current_id().await?;
        let player = match current.take() {
            Some(known) if known.player.id == id => known.player,
            _ => Arc::new(self.prepare(id).await?),
        };
        *current = Some(Current { player: player.clone(), confirmed: Some(Instant::now()) });
        Ok(player)
    }

    /// YouTube refused what this player signed, so it may use another one by now.
    pub async fn doubt(&self, player: &Arc<Player>) {
        if let Some(current) = &mut *self.current.lock().await
            && Arc::ptr_eq(&current.player, player)
        {
            current.confirmed = None;
        }
    }

    /// The script failed, so the next song starts over with a new thread and a new copy.
    pub async fn discard(&self, player: &Arc<Player>) {
        let mut current = self.current.lock().await;
        if matches!(&*current, Some(it) if Arc::ptr_eq(&it.player, player)) {
            *current = None;
            if let Some(directory) = self.cache.clone() {
                let id = player.id.clone();
                let _ = spawn_blocking(move || fs::remove_file(cache_file(&directory, &id))).await;
            }
        }
    }

    async fn current_id(&self) -> Result<String, PlayerError> {
        let text = self.fetch("iframe_api", "iframe_api").await?;
        player_id(&text).map(str::to_owned).ok_or(PlayerError::NoId)
    }

    async fn prepare(&self, id: String) -> Result<Player, PlayerError> {
        if let Some(directory) = self.cache.clone() {
            let wanted = id.clone();
            if let Some(reduced) = spawn_blocking(move || read_cache(&directory, &wanted)).await? {
                match start(id.clone(), reduced).await {
                    Ok(player) => return Ok(player),
                    Err(error) => tracing::warn!("the cached player script is of no use: {error}"),
                }
            }
        }
        let path = format!("s/player/{id}/player_es6.vflset/en_US/base.js");
        let source = self.fetch(&path, "the player script").await?;
        let since = Instant::now();
        let reduced = spawn_blocking(move || reduce(&source)).await??;
        tracing::info!("player {id}: kept {} KB, in {:?}", reduced.script.len() / 1024, since.elapsed());
        let player = start(id.clone(), reduced.clone()).await?;
        if let Some(directory) = self.cache.clone() {
            let written = spawn_blocking(move || write_cache(&directory, id, reduced)).await?;
            if let Err(error) = written {
                tracing::warn!("the player script could not be cached: {error}");
            }
        }
        Ok(player)
    }

    async fn fetch(&self, path: &str, what: &'static str) -> Result<String, PlayerError> {
        let request = self.http.get(format!("{}/{path}", self.origin));
        let response = request.timeout(DOWNLOAD_TIMEOUT).send().await?;
        if !response.status().is_success() {
            return Err(PlayerError::Status(what, response.status()));
        }
        Ok(response.text().await?)
    }
}

async fn start(id: String, reduced: Reduced) -> Result<Player, DecipherError> {
    Ok(Player { id, signature_timestamp: reduced.signature_timestamp, runtime: Runtime::start(reduced.script).await? })
}

/// `…/s/player/e03ac44d/www-widgetapi.vflset/…`, with escaped slashes. It ends up in a path, so it is checked.
fn player_id(iframe_api: &str) -> Option<&str> {
    let (_, rest) = iframe_api.split_once("player\\/")?;
    let (id, _) = rest.split_once("\\/")?;
    let valid = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    (!id.is_empty() && id.len() <= 64 && id.bytes().all(valid)).then_some(id)
}

#[derive(Serialize, Deserialize)]
struct Cached {
    format: u32,
    player_id: String,
    #[serde(flatten)]
    reduced: Reduced,
}

fn cache_file(directory: &Path, id: &str) -> PathBuf {
    directory.join(format!("player-{id}-v{FORMAT}.json"))
}

fn read_cache(directory: &Path, id: &str) -> Option<Reduced> {
    let bytes = fs::read(cache_file(directory, id)).ok()?;
    let cached: Cached = serde_json::from_slice(&bytes).ok()?;
    (cached.format == FORMAT && cached.player_id == id).then_some(cached.reduced)
}

fn write_cache(directory: &Path, id: String, reduced: Reduced) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    let file = cache_file(directory, &id);
    let cached = Cached { format: FORMAT, player_id: id, reduced };
    // Renamed into place, so that a reader never sees half of it
    let partial = file.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&partial, serde_json::to_vec(&cached)?)?;
    fs::rename(&partial, &file)?;
    // Players that YouTube no longer uses
    for entry in fs::read_dir(directory)?.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("player-") && name.ends_with(".json") && entry.path() != file {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_player_id_is_read_and_checked() {
        let api = |id: &str| format!(r"var u = 'https:\/\/a.test\/s\/player\/{id}\/w.vflset\/w.js';");
        assert_eq!(player_id(&api("e03ac44d")), Some("e03ac44d"));
        assert_eq!(player_id(&api("../../etc")), None);
        assert_eq!(player_id(&api("")), None);
        assert_eq!(player_id("nothing"), None);
    }

    #[test]
    fn the_cache_ignores_what_it_did_not_write_and_keeps_one_player() {
        let directory = tempfile::tempdir().unwrap();
        let at = directory.path().join("made/on/demand");
        let reduced = Reduced { signature_timestamp: 1, script: "f".into() };
        assert_eq!(read_cache(&at, "a"), None);
        write_cache(&at, "a".into(), reduced.clone()).unwrap();
        assert_eq!(read_cache(&at, "a"), Some(reduced.clone()));
        write_cache(&at, "b".into(), reduced.clone()).unwrap();
        assert_eq!(read_cache(&at, "a"), None);
        assert_eq!(fs::read_dir(&at).unwrap().count(), 1);

        fs::rename(cache_file(&at, "b"), cache_file(&at, "c")).unwrap();
        assert_eq!(read_cache(&at, "c"), None);
        fs::write(cache_file(&at, "b"), "{\"format\":1,\"pla").unwrap();
        assert_eq!(read_cache(&at, "b"), None);
        write_cache(&at, "b".into(), reduced.clone()).unwrap();
        assert_eq!(read_cache(&at, "b"), Some(reduced));
    }
}
