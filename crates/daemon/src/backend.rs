//! Answers requests in the InnerTube format from whichever source it was started with. Everything above it is unaware of the difference.
use std::{
    io::{self, Read, Seek, SeekFrom},
    path::PathBuf,
    sync::{Arc, Mutex},
};

use avocado_catalog::{Catalog, Song};
use avocado_innertube::{
    LikeStatus, PageResponse, PlayerResponse,
    youtube::{LYRICS, Reply, YouTube},
};
use bytes::Bytes;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::broadcast;

use crate::{
    audio::MediaSource,
    components::Components,
    fixtures::Fixtures,
    instance::Paths,
    protocol::Source,
    songs::{SongError, Songs},
    stream::Stream,
};

/// Links of the catalog lead nowhere outside this app, so they get a scheme of their own.
const SHARE_ORIGIN: &str = "avocado:/";

pub type Body = Map<String, Value>;

pub fn failure(status: u16, message: &str, name: &str) -> Reply {
    Reply { status, json: json!({ "error": { "code": status, "message": message, "status": name } }) }
}

/// A song ready to be decoded, and what the server said about it.
pub struct Audio {
    pub media: Box<dyn MediaSource>,
    /// The same file again, for reading elsewhere in it.
    pub again: Box<dyn MediaSource>,
    pub seconds: Option<f64>,
    pub loudness_db: f64,
}
/// Something passed through here that the desktop may show too.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    Rated {
        video_id: String,
        status: LikeStatus,
    },
    Playlists,
    /// A page of lyrics was read.
    Lyrics {
        page: String,
        words: String,
    },
}
pub enum File {
    Synthesized(Arc<Song>),
    Fetched(Stream, String),
}
impl File {
    pub fn len(&self) -> u64 {
        match self {
            Self::Synthesized(song) => song.len(),
            Self::Fetched(stream, _) => stream.len(),
        }
    }
    pub fn mime_type(&self) -> &str {
        match self {
            Self::Synthesized(_) => "audio/wav",
            Self::Fetched(_, kind) => kind,
        }
    }
    /// Up to `count` bytes, and none only at the end. Blocks while they are composed or downloaded.
    pub fn read(&self, at: u64, count: usize) -> io::Result<Bytes> {
        match self {
            Self::Synthesized(song) => Ok(song.read(at, count).into()),
            Self::Fetched(stream, _) => stream.read(at, count),
        }
    }
}

pub struct Backend {
    catalog: Arc<Catalog>,
    fixtures: Mutex<Fixtures>,
    fixtures_folder: PathBuf,
    youtube: YouTube,
    songs: Songs,
    source: Source,
    edits: broadcast::Sender<Edit>,
}
impl Backend {
    pub fn new(paths: &Paths, source: Source, components: Components) -> Self {
        Self {
            catalog: Arc::new(Catalog::open(Some(paths.data.join("library.json")))),
            fixtures: Mutex::default(),
            fixtures_folder: paths.fixtures(),
            youtube: YouTube::new(),
            songs: Songs::new(components),
            source,
            edits: broadcast::channel(64).0,
        }
    }
    pub fn source(&self) -> Source {
        self.source
    }
    pub fn components(&self) -> &Components {
        self.songs.components()
    }
    pub fn edits(&self) -> broadcast::Receiver<Edit> {
        self.edits.subscribe()
    }
    /// Where the app says a page is, from a path such as `/watch?v=…`.
    pub fn link(&self, path: &str) -> String {
        let origin = if self.source == Source::Catalog { SHARE_ORIGIN } else { "https://music.youtube.com" };
        format!("{origin}{path}")
    }

    pub async fn post(&self, endpoint: &str, body: Body) -> Reply {
        let edit = edit_of(endpoint, &body);
        let page =
            body.get("browseId").and_then(Value::as_str).filter(|id| endpoint == "browse" && id.starts_with(LYRICS)).map(str::to_owned);
        let reply = self.answer(endpoint, body).await;
        if let Some(edit) = edit.filter(|_| (200..300).contains(&reply.status)) {
            // Fails when nobody wants to know
            let _ = self.edits.send(edit);
        }
        if let Some(page) = page
            && let Some(words) = PageResponse::deserialize(&reply.json).ok().and_then(|response| response.lyrics())
        {
            let _ = self.edits.send(Edit::Lyrics { page, words });
        }
        reply
    }
    async fn answer(&self, endpoint: &str, body: Body) -> Reply {
        if !avocado_catalog::ENDPOINTS.contains(&endpoint) {
            return failure(404, "There is no such endpoint.", "NOT_FOUND");
        }
        match self.source {
            Source::Catalog => self.ask_catalog(endpoint, body).await,
            _ if endpoint == "player" => self.real_song(body.get("videoId").and_then(Value::as_str).unwrap_or_default()).await,
            Source::Live => self.youtube.forward(endpoint, body).await,
            Source::Fixtures => {
                let mut fixtures = self.fixtures.lock().unwrap_or_else(|e| e.into_inner());
                fixtures.refresh(&self.fixtures_folder);
                let missing = || failure(404, "That was not recorded. Fixtures only replay a few captured pages.", "NOT_FOUND");
                fixtures.respond(endpoint, &body).map_or_else(missing, |json| Reply { status: 200, json })
            }
        }
    }
    async fn ask_catalog(&self, endpoint: &str, body: Body) -> Reply {
        let (catalog, endpoint) = (self.catalog.clone(), endpoint.to_owned());
        // Quick, except for the first `player` of a song, which composes it
        let response = tokio::task::spawn_blocking(move || catalog.respond(&endpoint, &body, SHARE_ORIGIN)).await.ok().flatten();
        let Some(Value::Object(response)) = response else {
            return failure(404, "Requested entity was not found.", "NOT_FOUND");
        };
        let mut json = json!({ "responseContext": { "serviceTrackingParams": [] }, "trackingParams": "" });
        if let Some(envelope) = json.as_object_mut() {
            envelope.extend(response);
        }
        Reply { status: 200, json }
    }
    async fn real_song(&self, video_id: &str) -> Reply {
        if !is_video_id(video_id) {
            return failure(400, "Not a video id.", "INVALID_ARGUMENT");
        }
        match self.songs.get(video_id).await {
            Ok(song) => Reply { status: 200, json: song.player_response.clone() },
            Err(SongError::Refused(reason)) => {
                Reply { status: 200, json: json!({ "playabilityStatus": { "status": "UNPLAYABLE", "reason": reason } }) }
            }
            Err(SongError::NotFound(reason)) => failure(502, &reason, "UNAVAILABLE"),
        }
    }

    /// The file behind the address in a `player` response.
    pub async fn file(&self, video_id: &str) -> Option<File> {
        if self.source == Source::Catalog {
            return self.catalog.song(video_id).map(File::Synthesized);
        }
        if !is_video_id(video_id) {
            return None;
        }
        let song = self.songs.get(video_id).await.ok()?;
        Some(File::Fetched(song.audio.clone(), song.mime_type.clone()))
    }
    /// Has a song at hand that is about to be needed.
    pub async fn prepare(&self, video_id: &str) {
        if self.source != Source::Catalog && is_video_id(video_id) {
            // If it fails, it is asked for again when its turn comes
            let _ = self.songs.get(video_id).await;
        }
    }
    /// Errors are fit to be shown.
    pub async fn audio(&self, video_id: &str) -> Result<Audio, String> {
        let Reply { json, .. } = self.post("player", Body::from_iter([("videoId".into(), video_id.into())])).await;
        if let Some(message) = json.pointer("/error/message").and_then(Value::as_str) {
            return Err(message.into());
        }
        let response = PlayerResponse::deserialize(json).unwrap_or_default();
        let format = response.streaming_data.unwrap_or_default().adaptive_formats.into_iter();
        let format = format.filter(|_| response.playability_status.status == "OK").find(|f| f.url.is_some());
        let unavailable = || response.playability_status.reason.clone().unwrap_or_else(|| "This song is not available.".into());
        let format = format.ok_or_else(unavailable)?;
        let media = Box::new(FileReader { file: self.file(video_id).await.ok_or_else(unavailable)?, at: 0 });
        let again = Box::new(FileReader { file: self.file(video_id).await.ok_or_else(unavailable)?, at: 0 });
        let seconds = |field: Option<String>| field?.parse::<f64>().ok().map(|ms| ms / 1000.);
        Ok(Audio { media, again, seconds: seconds(format.approx_duration_ms), loudness_db: format.loudness_db.unwrap_or_default() })
    }
}

fn edit_of(endpoint: &str, body: &Body) -> Option<Edit> {
    let status = match endpoint {
        "like/like" => LikeStatus::Like,
        "like/dislike" => LikeStatus::Dislike,
        "like/removelike" => LikeStatus::Indifferent,
        "playlist/create" | "playlist/delete" | "browse/edit_playlist" => return Some(Edit::Playlists),
        _ => return None,
    };
    let video_id = body.get("target")?.get("videoId").and_then(Value::as_str);
    // Rating a playlist puts it into the library, or takes it out
    Some(video_id.map_or(Edit::Playlists, |id| Edit::Rated { video_id: id.into(), status }))
}
fn is_video_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

struct FileReader {
    file: File,
    at: u64,
}
impl Read for FileReader {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let bytes = self.file.read(self.at, into.len())?;
        into[..bytes.len()].copy_from_slice(&bytes);
        self.at += bytes.len() as u64;
        Ok(bytes.len())
    }
}
impl Seek for FileReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.file.len().checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}
impl MediaSource for FileReader {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.file.len())
    }
}
