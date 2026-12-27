//! Real songs: where they are is found by a component, and they are downloaded from there.
use std::{io, ops::Range, sync::Arc, time::Duration};

use anyhow::Context;
use avocado_innertube::{server::File, youtube::USER_AGENT};
use bytes::Bytes;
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

impl File for Song {
    fn len(&self) -> u64 {
        self.audio.len()
    }
    fn mime_type(&self) -> &str {
        &self.mime_type
    }
    fn read(&self, at: u64, count: usize) -> io::Result<Bytes> {
        self.audio.read(at, count)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SongError {
    /// The song is there but won't play, for this reason.
    Refused(String),
    /// None was found, though there should be one. Fit to be shown.
    NotFound(String),
}

/// Songs that were asked for lately, by their ids.
pub struct Recent(Cache<String, Arc<Song>>);
impl Default for Recent {
    fn default() -> Self {
        let megabytes = |_: &String, song: &Arc<Song>| u32::try_from(song.audio.len().div_ceil(1 << 20)).unwrap_or(u32::MAX);
        Self(Cache::builder().weigher(megabytes).max_capacity(MAX_MEGABYTES).eviction_policy(EvictionPolicy::lru()).build())
    }
}
impl Recent {
    /// Requests for the same song at the same time share one download, and only successes are kept, since refusals may pass.
    pub async fn get(&self, id: &str, find: impl Future<Output = Result<Song, SongError>>) -> Result<Arc<Song>, SongError> {
        if self.0.get(id).await.is_some_and(|song| song.audio.has_failed()) {
            self.0.invalidate(id).await;
        }
        let find = async { find.await.map(Arc::new) };
        self.0.try_get_with(id.to_owned(), find).await.map_err(|error: Arc<SongError>| (*error).clone())
    }
}

pub struct Songs {
    components: Components,
    http: Client,
    recent: Recent,
}
impl Songs {
    /// # Panics
    /// If the system offers no way to make TLS connections.
    pub fn new(components: Components) -> Self {
        // It has no cookie store unless given one
        let http = Client::builder().user_agent(USER_AGENT).timeout(TIMEOUT).build().expect("TLS is available");
        Self { components, http, recent: Recent::default() }
    }
    pub async fn get(&self, video_id: &str) -> Result<Arc<Song>, SongError> {
        self.recent.get(video_id, self.find(video_id)).await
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
        let headers = HeaderMap::from_iter(found.headers.iter().filter_map(header));
        let (http, url) = (self.http.clone(), Url::parse(&found.url)?);
        let request = move |part: Range<u64>| {
            let mut url = url.clone();
            url.query_pairs_mut().append_pair("range", &format!("{}-{}", part.start, part.end - 1));
            http.get(url).headers(headers.clone())
        };
        let source = Source { request: Box::new(request), len: found.content_length };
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
