//! A client for the real API, signed out: no cookies, no account.
mod api;
mod decipher;
mod player;
mod session;
mod song;
mod webm;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use moka::future::Cache;
use moka::policy::EvictionPolicy;
use reqwest::Client;
use serde_json::{Map, Value, json};

use api::{Api, ApiError};
use player::Players;
pub use song::{Song, SongError};

const MUSIC: &str = "https://music.youtube.com";
const WWW: &str = "https://www.youtube.com";
/// A current desktop browser, since the API is asked as its web client.
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:162.0) Gecko/20100101 Firefox/162.0";
const TIMEOUT: Duration = Duration::from_secs(15);
/// Each takes about a megabyte.
const MAX_SONGS: u64 = 12;

/// Everything that only reads. The rest needs an account.
const READS: &[&str] = &["guide", "browse", "search", "next", "music/get_search_suggestions", "music/get_queue", "share/get_share_panel"];

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub json: Value,
}

impl Reply {
    fn failure(code: u16, message: &str, status: &str) -> Self {
        Self { status: code, json: json!({ "error": { "code": code, "message": message, "status": status } }) }
    }
}

/// Clones share their connections, session and songs.
#[derive(Clone)]
pub struct YouTube(Arc<Inner>);

struct Inner {
    http: Client,
    api: Api,
    players: Players,
    songs: Cache<String, Arc<Song>>,
}

impl YouTube {
    /// `cache`: directory for the extracted player script; `None`: memory only.
    ///
    /// # Panics
    /// If the system offers no way to make TLS connections.
    pub fn new(cache: Option<PathBuf>) -> Self {
        Self::with_origins(MUSIC, WWW, cache)
    }

    #[doc(hidden)]
    pub fn with_origins(music: &str, www: &str, cache: Option<PathBuf>) -> Self {
        // It has no cookie store unless given one
        let http = Client::builder().user_agent(USER_AGENT).timeout(TIMEOUT).build().expect("TLS is available");
        Self(Arc::new(Inner {
            api: Api::new(http.clone(), music.to_owned()),
            players: Players::new(http.clone(), www.to_owned(), cache),
            http,
            songs: Cache::builder().max_capacity(MAX_SONGS).eviction_policy(EvictionPolicy::lru()).build(),
        }))
    }

    /// Forwards a reading request as the web client. Others are refused without asking YouTube.
    pub async fn forward(&self, endpoint: &str, body: Map<String, Value>) -> Reply {
        if !READS.contains(&endpoint) {
            let message = "Live is signed out, so it can’t change anything. Switch to Catalog to like, save or subscribe.";
            return Reply::failure(401, message, "UNAUTHENTICATED");
        }
        match self.0.api.post(endpoint, body).await {
            Ok(answer) => Reply { status: answer.status.as_u16(), json: answer.json },
            Err(error @ ApiError::NotJson(_)) => Reply::failure(502, &error.to_string(), "UNAVAILABLE"),
            Err(error) => {
                tracing::error!("{endpoint} failed: {error}");
                Reply::failure(502, "YouTube Music could not be reached.", "UNAVAILABLE")
            }
        }
    }

    /// The first minute of a song. Requests for the same song at the same time share one download, and only
    /// successes are kept, since refusals may pass.
    pub async fn opening(&self, video_id: &str) -> Result<Arc<Song>, SongError> {
        let inner = &self.0;
        let fetch = async { song::fetch(&inner.http, &inner.api, &inner.players, video_id).await.map(Arc::new) };
        inner.songs.try_get_with_by_ref(video_id, fetch).await.map_err(|error: Arc<SongError>| (*error).clone())
    }
}
