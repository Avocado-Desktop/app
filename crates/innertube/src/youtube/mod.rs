//! A client for the real API, signed out: no cookies, no account.
mod api;
mod session;

use std::sync::Arc;
use std::time::Duration;

use reqwest::Client;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use api::{Api, ApiError};

use crate::LyricsData;

const MUSIC: &str = "https://music.youtube.com";
/// A current desktop browser, since the API is asked as its web client.
pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:162.0) Gecko/20100101 Firefox/162.0";
const TIMEOUT: Duration = Duration::from_secs(15);

/// What ids of lyrics start with.
pub const LYRICS: &str = "MPLYt";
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

/// Clones share their connections and session.
#[derive(Clone)]
pub struct YouTube(Arc<Api>);

impl YouTube {
    /// # Panics
    /// If the system offers no way to make TLS connections.
    #[expect(clippy::new_without_default, reason = "it can panic")]
    pub fn new() -> Self {
        Self::with_origin(MUSIC)
    }

    #[doc(hidden)]
    pub fn with_origin(music: &str) -> Self {
        // It has no cookie store unless given one
        let http = Client::builder().user_agent(USER_AGENT).timeout(TIMEOUT).build().expect("TLS is available");
        Self(Arc::new(Api::new(http, music.to_owned())))
    }

    /// Forwards a reading request as the web client. Others are refused without asking YouTube.
    /// Lyrics are the exception: they come with times if there are any, which only the phone apps get.
    pub async fn forward(&self, endpoint: &str, body: Map<String, Value>) -> Reply {
        if !READS.contains(&endpoint) {
            let message = "Live is signed out, so it can’t change anything. Switch to Catalog to like, save or subscribe.";
            return Reply::failure(401, message, "UNAUTHENTICATED");
        }
        let lyrics = body.get("browseId").and_then(Value::as_str).filter(|id| endpoint == "browse" && id.starts_with(LYRICS));
        if let Some(id) = lyrics
            && let Some(json) = self.timed_lyrics(id).await
        {
            return Reply { status: 200, json };
        }
        match self.0.post(endpoint, body).await {
            Ok(answer) => Reply { status: answer.status.as_u16(), json: answer.json },
            Err(error @ ApiError::NotJson(_)) => Reply::failure(502, &error.to_string(), "UNAVAILABLE"),
            Err(error) => {
                tracing::error!("{endpoint} failed: {error}");
                Reply::failure(502, "YouTube Music could not be reached.", "UNAVAILABLE")
            }
        }
    }

    /// `None` when the web client's answer is as good, or the phone app's failed.
    async fn timed_lyrics(&self, id: &str) -> Option<Value> {
        let request = Map::from_iter([("browseId".to_owned(), id.into())]);
        let answer = self.0.post_as_phone("browse", request).await;
        let mut answer = answer.inspect_err(|error| tracing::warn!("Timed lyrics: {error}")).ok()?;
        let data = answer.pointer_mut("/contents/elementRenderer/newElement/type/componentType/model/timedLyricsModel/lyricsData")?;
        let lines = data.get_mut("timedLyricsData")?.take();
        if !LyricsData::deserialize(json!({ "timedLyricsData": lines })).ok()?.is_timed() {
            return None;
        }
        // The rest is half a megabyte of switches for experiments
        let data = json!({ "timedLyricsData": lines, "sourceMessage": data.get("sourceMessage") });
        let model = json!({ "timedLyricsModel": { "lyricsData": data } });
        Some(json!({ "contents": { "elementRenderer": { "newElement": { "type": { "componentType": { "model": model } } } } } }))
    }
}
