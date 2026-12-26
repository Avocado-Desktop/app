//! Real songs: where they are is found by a component, and they are downloaded from there.
use std::{sync::Arc, time::Duration};

use anyhow::Context;
use avocado_innertube::youtube::USER_AGENT;
use moka::{future::Cache, policy::EvictionPolicy};
use reqwest::{
    Client, Url,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use serde_json::{Value, json};

use crate::{
    components::{Answer, Components, Found, request},
    stream::{Source, Stream},
};

/// Of songs, which are kept in memory. One takes a few of them.
const MAX_MEGABYTES: u64 = 128;
const TIMEOUT: Duration = Duration::from_secs(15);

pub struct Song {
    pub audio: Stream,
    pub mime_type: String,
    /// The `player` response to give out for it.
    pub player_response: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SongError {
    /// The song is there but won't play, for this reason.
    Refused(String),
    /// None was found, though there should be one. Fit to be shown.
    NotFound(String),
}

/// What makes one song different from another.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    video_id: String,
}

pub struct Songs {
    components: Components,
    http: Client,
    cache: Cache<Key, Arc<Song>>,
}
impl Songs {
    /// # Panics
    /// If the system offers no way to make TLS connections.
    pub fn new(components: Components) -> Self {
        // It has no cookie store unless given one
        let http = Client::builder().user_agent(USER_AGENT).timeout(TIMEOUT).build().expect("TLS is available");
        let megabytes = |_: &Key, song: &Arc<Song>| u32::try_from(song.audio.len().div_ceil(1 << 20)).unwrap_or(u32::MAX);
        let cache = Cache::builder().weigher(megabytes).max_capacity(MAX_MEGABYTES).eviction_policy(EvictionPolicy::lru()).build();
        Self { components, http, cache }
    }
    pub fn components(&self) -> &Components {
        &self.components
    }
    /// Requests for the same song at the same time share one download, and only successes are kept, since refusals may pass.
    pub async fn get(&self, video_id: &str) -> Result<Arc<Song>, SongError> {
        let key = Key { video_id: video_id.into() };
        if self.cache.get(&key).await.is_some_and(|song| song.audio.has_failed()) {
            self.cache.invalidate(&key).await;
        }
        let find = async { self.find(video_id).await.map(Arc::new) };
        self.cache.try_get_with(key, find).await.map_err(|error: Arc<SongError>| (*error).clone())
    }

    async fn find(&self, video_id: &str) -> Result<Song, SongError> {
        let resolvers = self.components.resolvers().await.map_err(SongError::NotFound)?;
        for resolver in resolvers {
            let found = match resolver.ask(&request(video_id)).await {
                Ok(Answer::Unplayable { unplayable }) => return Err(SongError::Refused(unplayable)),
                Ok(Answer::Found(found)) => self.open(&found).await.map(|audio| (audio, found)),
                Err(error) => Err(error),
            };
            self.components.report(&resolver, found.as_ref().err());
            if let Ok((audio, found)) = found {
                let player_response = describe(video_id, &found);
                return Ok(Song { audio, mime_type: found.mime_type, player_response });
            }
        }
        Err(SongError::NotFound("YouTube didn’t let this song play. An update of the components may help: see Settings.".into()))
    }
    async fn open(&self, found: &Found) -> anyhow::Result<Stream> {
        let header = |(name, value): (&String, &String)| Some((name.parse::<HeaderName>().ok()?, value.parse::<HeaderValue>().ok()?));
        let source = Source {
            http: self.http.clone(),
            url: Url::parse(&found.url)?,
            headers: HeaderMap::from_iter(found.headers.iter().filter_map(header)),
            len: found.content_length,
        };
        Stream::open(source).await?.context("YouTube refused to send all of it")
    }
}

fn describe(video_id: &str, found: &Found) -> Value {
    let Found { itag, mime_type, duration_ms, .. } = found;
    let duration = duration_ms.max(0.).round();
    json!({
        "playabilityStatus": { "status": "OK" },
        "streamingData": { "expiresInSeconds": "21540", "adaptiveFormats": [{
            "itag": itag, "mimeType": mime_type, "bitrate": found.bitrate, "loudnessDb": found.loudness_db,
            "url": format!("/videoplayback?id={video_id}&itag={itag}&source=youtube"),
            "contentLength": found.content_length.to_string(), "approxDurationMs": duration.to_string(),
        }] },
        "videoDetails": {
            "videoId": video_id, "title": found.title, "author": found.author, "lengthSeconds": (duration / 1000.).round().to_string(),
        },
    })
}
