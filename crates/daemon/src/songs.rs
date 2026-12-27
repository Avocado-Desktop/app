//! Real songs: where they are is found by a component, and they are downloaded from there.
use std::{collections::BTreeMap, io, ops::Range, sync::Arc, time::Duration};

use anyhow::Context;
use avocado_innertube::{
    server::{File, Video},
    youtube::{Access, USER_AGENT, YouTube},
};
use bytes::Bytes;
use moka::{future::Cache, policy::EvictionPolicy};
use reqwest::{
    Client, RequestBuilder, Url,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use serde_json::{Value, json};

use crate::{
    components::{Answer, Components, Found, Resolver, request},
    shelf::CacheFiles,
    stream::{Pace, Source, Stream},
};

/// Of songs, whose files stay open for as long.
const MAX_SONGS: u64 = 4;
/// Of videos it is only known where they are.
const MAX_VIDEOS: u64 = 64;
/// Of videos that are being watched. Their files are large.
const MAX_WATCHED: u64 = 2;
/// How much of a video is downloaded in advance.
const AHEAD: u64 = 4 << 20;
const TIMEOUT: Duration = Duration::from_secs(15);

pub struct Song {
    pub audio: Stream,
    pub mime_type: String,
    /// The `player` response to give out for it.
    pub player_response: Value,
    film: Option<Arc<Film>>,
}
impl Song {
    /// One that has nothing to be seen.
    pub fn new(audio: Stream, mime_type: String, player_response: Value) -> Self {
        Self { audio, mime_type, player_response, film: None }
    }
}
/// Where the picture that goes with a song is.
struct Film {
    video: Video,
    request: Request,
}
type Request = Box<dyn Fn(Range<u64>) -> RequestBuilder + Send + Sync>;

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
    fn is_whole(&self) -> Option<bool> {
        self.audio.is_whole()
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
        Self(Cache::builder().max_capacity(MAX_SONGS).eviction_policy(EvictionPolicy::lru()).build())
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

/// Such a file while it is watched.
struct Watched(Stream);
impl File for Watched {
    fn len(&self) -> u64 {
        self.0.len()
    }
    fn mime_type(&self) -> &str {
        "video/mp4"
    }
    fn read(&self, at: u64, count: usize) -> io::Result<Bytes> {
        self.0.read(at, count)
    }
    fn is_whole(&self) -> Option<bool> {
        self.0.is_whole()
    }
}

pub struct Songs {
    components: Components,
    http: Client,
    recent: Recent,
    /// Where songs and videos are put while they are downloaded.
    files: Arc<CacheFiles>,
    /// Apart from the songs, which may be on the disk already.
    films: Cache<String, Arc<Film>>,
    watched: Cache<String, Arc<Watched>>,
    /// Whose songs they are, if anybody's.
    account: Option<YouTube>,
}
impl Songs {
    /// # Panics
    /// If the system offers no way to make TLS connections.
    pub fn new(components: Components, account: Option<YouTube>, files: Arc<CacheFiles>) -> Self {
        // It has no cookie store unless given one
        let http = Client::builder().user_agent(USER_AGENT).timeout(TIMEOUT).build().expect("TLS is available");
        Self {
            components,
            http,
            recent: Recent::default(),
            films: Cache::new(MAX_VIDEOS),
            watched: Cache::new(MAX_WATCHED),
            account,
            files,
        }
    }
    pub async fn get(&self, video_id: &str) -> Result<Arc<Song>, SongError> {
        let find = async {
            let song = self.find(video_id).await?;
            match &song.film {
                Some(film) => self.films.insert(video_id.to_owned(), film.clone()).await,
                None => self.films.invalidate(video_id).await,
            }
            Ok(song)
        };
        self.recent.get(video_id, find).await
    }
    /// What there is to see, if the song was asked for before.
    pub async fn video(&self, video_id: &str) -> Option<Video> {
        self.films.get(video_id).await.map(|film| film.video)
    }
    /// Its file, which is downloaded as it is read.
    pub async fn film(&self, video_id: &str) -> Option<Arc<dyn File>> {
        if let Some(watched) = self.watched.get(video_id).await {
            if !watched.0.has_failed() {
                return Some(watched);
            }
            self.watched.invalidate(video_id).await;
            self.films.invalidate(video_id).await;
        }
        let open = async {
            if let Some(film) = self.films.get(video_id).await
                && let Some(watched) = self.watch(film).await
            {
                return Some(watched);
            }
            // Addresses are good for some hours, and may have to be found once more
            self.films.invalidate(video_id).await;
            let film = self.find(video_id).await.ok()?.film?;
            self.films.insert(video_id.to_owned(), film.clone()).await;
            self.watch(film).await
        };
        Some(self.watched.optionally_get_with(video_id.to_owned(), open).await?)
    }
    async fn watch(&self, film: Arc<Film>) -> Option<Arc<Watched>> {
        let len = film.video.len;
        let pace = Some(Pace { ahead: AHEAD, complete: self.files.may_keep(len) });
        let source = Source { request: Box::new(move |part| (film.request)(part)), len, pace };
        Some(Arc::new(Watched(Stream::open(source, self.files.folder()).await.ok()??)))
    }

    async fn find(&self, video_id: &str) -> Result<Song, SongError> {
        let resolvers = self.components.resolvers().await.map_err(SongError::NotFound)?;
        let resolvers: Vec<_> = resolvers.iter().collect();
        let Some(account) = &self.account else { return self.ask(&resolvers, video_id, None).await };
        let as_listener = async || {
            let accepting: Vec<_> = resolvers.iter().copied().filter(|resolver| resolver.accepts(SESSION)).collect();
            let access = if accepting.is_empty() { None } else { account.access().await };
            Some(self.ask(&accepting, video_id, Some(session(&access?))).await)
        };
        // Better sound, if that can be had
        let pays = account.has_premium().await;
        if pays && let Some(Ok(song)) = as_listener().await {
            return Ok(song);
        }
        // Otherwise without the account, which nobody needs to know about for most songs
        let plain = self.ask(&resolvers, video_id, None).await;
        if let Err(SongError::Refused(_)) = &plain
            && !pays
            && let Some(answer) = as_listener().await
        {
            // Such as one that isn't for everybody's age. What was said to the listener is the better reason
            return answer.or_else(|error| if let SongError::Refused(_) = error { Err(error) } else { plain });
        }
        plain
    }
    async fn ask(&self, resolvers: &[&Resolver], video_id: &str, session: Option<Value>) -> Result<Song, SongError> {
        let mut request = request(video_id);
        request.extend(session.map(|session| (SESSION.to_owned(), session)));
        for resolver in resolvers {
            let found = match resolver.ask(&request).await {
                Ok(Answer::Unplayable { unplayable }) => return Err(SongError::Refused(unplayable)),
                Ok(Answer::Found(found)) => self.open(&found).await.map(|audio| (audio, found)),
                Err(error) => Err(error),
            };
            if let (Some(account), Ok((_, found))) = (&self.account, &found) {
                account.take_cookies(&found.cookies);
            }
            self.components.report(resolver, found.as_ref().err());
            if let Ok((audio, found)) = found {
                let player_response = describe(video_id, &found);
                let film = found.video.as_ref().and_then(|video| {
                    let request = Box::new(self.request(&video.url, &found.headers).ok()?);
                    let video = Video { len: video.content_length, width: video.width, height: video.height };
                    Some(Arc::new(Film { video, request }))
                });
                return Ok(Song { audio, mime_type: found.mime_type, player_response, film });
            }
        }
        Err(SongError::NotFound("YouTube didn’t let this song play. An update of the components may help: see Settings.".into()))
    }
    /// How to ask for a part of what is there.
    fn request(&self, url: &str, headers: &BTreeMap<String, String>) -> anyhow::Result<impl Fn(Range<u64>) -> RequestBuilder + use<>> {
        let header = |(name, value): (&String, &String)| Some((name.parse::<HeaderName>().ok()?, value.parse::<HeaderValue>().ok()?));
        let headers = HeaderMap::from_iter(headers.iter().filter_map(header));
        let (http, url) = (self.http.clone(), Url::parse(url)?);
        Ok(move |part: Range<u64>| {
            let mut url = url.clone();
            url.query_pairs_mut().append_pair("range", &format!("{}-{}", part.start, part.end - 1));
            http.get(url).headers(headers.clone())
        })
    }
    async fn open(&self, found: &Found) -> anyhow::Result<Stream> {
        let source = Source { request: Box::new(self.request(&found.url, &found.headers)?), len: found.content_length, pace: None };
        Stream::open(source, self.files.folder()).await?.context("YouTube refused to send all of it")
    }
}

/// The name of what follows, in a request.
const SESSION: &str = "session";
/// What a resolver gets to act for the listener.
fn session(access: &Access) -> Value {
    let cookies = access.login.cookies.iter().filter(|cookie| cookie.domain == "youtube.com");
    json!({
        "cookies": cookies.map(|cookie| format!("{}={}", cookie.name, cookie.value)).collect::<Vec<_>>().join("; "),
        "userAgent": access.login.agent, "visitorData": access.visitor_data, "index": access.index, "user": access.user,
        "channel": access.login.channel.id,
    })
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
