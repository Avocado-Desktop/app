//! A music server of the listener's own, which speaks OpenSubsonic. Its pages are made here, in the format of YouTube Music.
mod account;
mod client;
mod model;
mod pages;

use std::{ops::Range, path::PathBuf, sync::Arc, time::Duration};

use avocado_innertube::server::{Answer, Body, File, Reply, Server};
use avocado_library::strings::encode_uri_component;
use bytes::Bytes;
use moka::future::Cache;
use reqwest::{
    Response, StatusCode,
    header::{CONTENT_RANGE, CONTENT_TYPE, RANGE},
};
use serde_json::json;

pub use self::account::Starred;
pub use self::client::{Client, Fault, Login, Tried};
use self::model::{Child, Covers};
use crate::{
    songs::{Recent, Song, SongError},
    stream::{Source, Stream},
};

const COVERS_BYTES: u64 = 24 << 20;
const COVER_TIMEOUT: Duration = Duration::from_secs(20);
const PART_TIMEOUT: Duration = Duration::from_secs(30);
/// For one that comes whole.
const SONG_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Only to see whether the server sends parts.
const FIRST: Range<u64> = 0..2;

#[derive(Clone)]
pub struct Cover {
    pub mime_type: String,
    pub bytes: Bytes,
}

pub struct Subsonic {
    id: String,
    origin: String,
    client: Arc<Client>,
    recent: Recent,
    /// Where songs are put while they are downloaded.
    folder: PathBuf,
    covers: Cache<(String, u32), Cover>,
}
impl Subsonic {
    /// `id`: of the profile. It is in the addresses of covers, so that those of one aren't taken for those of another.
    pub fn new(id: String, login: Login, folder: PathBuf) -> Self {
        let weigh = |_: &(String, u32), cover: &Cover| u32::try_from(cover.bytes.len()).unwrap_or(u32::MAX);
        Self {
            id,
            origin: format!("https://{}", login.host()),
            client: Arc::new(Client::new(login)),
            recent: Recent::default(),
            folder,
            covers: Cache::builder().weigher(weigh).max_capacity(COVERS_BYTES).build(),
        }
    }
    pub fn login(&self) -> &Login {
        &self.client.login
    }
    fn model(&self) -> Covers<'_> {
        Covers(&self.id)
    }

    /// `id` as in the addresses of [`Covers`].
    pub async fn cover(&self, id: &str, size: u32) -> Option<Cover> {
        let fetch = async {
            let size = size.to_string();
            let request = self.client.request("getCoverArt", &[("id", id), ("size", &size)]).await.ok()?;
            let answer = request.timeout(COVER_TIMEOUT).send().await.ok()?.error_for_status().ok()?;
            let mime_type = mime_type(&answer).filter(|kind| kind.starts_with("image/"))?;
            Some(Cover { mime_type, bytes: answer.bytes().await.ok()? })
        };
        self.covers.optionally_get_with((id.to_owned(), size), fetch).await
    }

    async fn song(&self, id: &str) -> Result<Arc<Song>, SongError> {
        self.recent.get(id, self.find(id)).await
    }
    async fn find(&self, id: &str) -> Result<Song, SongError> {
        let song: Child = self.client.get("getSong", "song", &[("id", id)]).await.map_err(|fault| match fault {
            Fault::Refused(..) => SongError::Refused(fault.to_string()),
            _ => SongError::NotFound(fault.to_string()),
        })?;
        let raw = if song.is_playable() { self.open(id, "raw").await? } else { None };
        let (audio, mime_type) = match raw {
            Some(opened) => opened,
            None => {
                let opened = self.open(id, "mp3").await?;
                opened.ok_or_else(|| SongError::Refused("Your music server can’t send this song in a format that plays here.".into()))?
            }
        };
        let milliseconds = song.duration.unwrap_or_default().max(0.) * 1000.;
        let mut format = json!({
            "itag": 0, "mimeType": mime_type, "bitrate": song.bit_rate.unwrap_or_default() * 1000, "loudnessDb": song.loudness_db(),
            "url": format!("/videoplayback?id={}", encode_uri_component(id)), "contentLength": audio.len().to_string(),
        });
        if milliseconds > 0. {
            format["approxDurationMs"] = milliseconds.round().to_string().into();
        }
        let player_response = json!({
            "playabilityStatus": { "status": "OK" },
            "streamingData": { "expiresInSeconds": "21540", "adaptiveFormats": [format] },
            "videoDetails": {
                "videoId": id, "title": song.title, "author": song.artist, "lengthSeconds": (milliseconds / 1000.).round().to_string(),
            },
        });
        Ok(Song::new(audio, mime_type, player_response))
    }
    /// None: the server has no such file.
    async fn open(&self, id: &str, format: &str) -> Result<Option<(Stream, String)>, SongError> {
        let gone = |error: reqwest::Error| {
            tracing::debug!("A song: {}", error.without_url());
            SongError::NotFound(Fault::Unreachable.to_string())
        };
        let request = self.client.request("stream", &[("id", id), ("format", format)]).await;
        let request = request.map_err(|fault| SongError::NotFound(fault.to_string()))?;
        let Some(again) = request.try_clone() else { return Ok(None) };
        let first = request.timeout(SONG_TIMEOUT).header(RANGE, range(FIRST)).send().await.map_err(gone)?;
        let kind = mime_type(&first).unwrap_or_default();
        // An error comes as text
        if !first.status().is_success() || kind.starts_with("text/") || kind.ends_with("json") || kind.ends_with("xml") {
            return Ok(None);
        }
        let len = first.headers().get(CONTENT_RANGE).and_then(|range| range.to_str().ok()?.rsplit_once('/')?.1.parse().ok());
        if let (StatusCode::PARTIAL_CONTENT, Some(len)) = (first.status(), len) {
            let part = move |part| again.try_clone().expect("its body is in memory").timeout(PART_TIMEOUT).header(RANGE, range(part));
            if let Some(stream) = Stream::open(Source { request: Box::new(part), len, pace: None }, &self.folder).await.map_err(gone)? {
                return Ok(Some((stream, kind)));
            }
            return Ok(None);
        }
        Ok(Stream::whole(first, &self.folder).await.map_err(gone)?.map(|stream| (stream, kind)))
    }
}
fn range(part: Range<u64>) -> String {
    format!("bytes={}-{}", part.start, part.end - 1)
}
fn mime_type(answer: &Response) -> Option<String> {
    let kind = answer.headers().get(CONTENT_TYPE)?.to_str().ok()?;
    Some(kind.split(';').next().unwrap_or_default().trim().to_lowercase())
}

impl Server for Subsonic {
    fn id(&self) -> &str {
        &self.id
    }
    fn origin(&self) -> &str {
        &self.origin
    }
    fn post<'a>(&'a self, endpoint: &'a str, body: Body) -> Answer<'a, Reply> {
        Box::pin(async move {
            if endpoint != "player" {
                return self.page(endpoint, &body).await.map_or_else(Reply::from, |page| page.map_or_else(Reply::not_found, Reply::ok));
            }
            match self.song(body.get("videoId").and_then(|id| id.as_str()).unwrap_or_default()).await {
                Ok(song) => Reply::ok(song.player_response.clone()),
                Err(SongError::Refused(reason)) => Reply::ok(json!({ "playabilityStatus": { "status": "UNPLAYABLE", "reason": reason } })),
                Err(SongError::NotFound(reason)) => Reply::failure(502, &reason, "UNAVAILABLE"),
            }
        })
    }
    fn file<'a>(&'a self, id: &'a str) -> Answer<'a, Option<Arc<dyn File>>> {
        Box::pin(async move { Some(self.song(id).await.ok()? as Arc<dyn File>) })
    }
    fn prepare<'a>(&'a self, id: &'a str) -> Answer<'a, ()> {
        Box::pin(async move {
            // If it fails, it is asked for again when its turn comes
            let _ = self.song(id).await;
        })
    }
}
