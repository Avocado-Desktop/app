//! Audio of real songs. YouTube sends all of a song to those who show a token for it. Without one it sends about the
//! first minute and answers 403 to the rest, so that opening is fetched whole and becomes a file of its own.
use bytes::BytesMut;
use reqwest::Client;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use url::Url;

use super::api::{Api, ApiError};
use super::decipher::{Address, decipher};
use super::player::Players;
use super::proof::Proofs;
use super::stream::{CHUNK, Stream, read_chunk};
use super::webm;

pub struct Song {
    pub audio: Stream,
    pub mime_type: String,
    /// The player response to give out for this song.
    pub player_response: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SongError {
    /// YouTube has the song but won't play it, for this reason.
    #[error("{0}")]
    Refused(String),
    #[error("the song could not be fetched: {0}")]
    Unreachable(String),
}

impl SongError {
    fn unavailable() -> Self {
        Self::Refused("This song is not available.".into())
    }
}

fn unreachable(error: impl std::error::Error) -> SongError {
    // The outermost message of an HTTP error alone doesn't say what went wrong
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(error) = source {
        text = format!("{text}: {error}");
        source = error.source();
    }
    SongError::Unreachable(text)
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Playability {
    status: String,
    reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Format {
    itag: u32,
    mime_type: String,
    #[serde(default)]
    bitrate: u64,
    url: Option<String>,
    signature_cipher: Option<String>,
    cipher: Option<String>,
    content_length: Option<String>,
    approx_duration_ms: Option<String>,
    loudness_db: Option<f64>,
}

impl Format {
    fn address(&self) -> Option<Address<'_>> {
        let cipher = self.signature_cipher.as_ref().or(self.cipher.as_ref());
        let url = self.url.as_deref().map(Address::Url);
        url.or(cipher.map(|it| Address::Cipher(it)))
    }
}

pub async fn fetch(http: &Client, api: &Api, players: &Players, proofs: &Proofs, video_id: &str) -> Result<Song, SongError> {
    let player = players.get().await.map_err(unreachable)?;
    let (answer, token) = tokio::join!(api.post("player", request(video_id, player.signature_timestamp)), proofs.token(video_id));
    let answer = answer.map_err(unreachable)?;
    if !answer.status.is_success() {
        let status = answer.status.as_u16();
        return Err(unreachable(ApiError::Status(status)));
    }
    let response = &answer.json;
    let playability = Playability::deserialize(&response["playabilityStatus"]).unwrap_or_default();
    match playability.status.as_str() {
        "OK" => {}
        // Of a removed video, where the reason is about videos in general
        "ERROR" => return Err(SongError::unavailable()),
        _ => {
            return Err(playability.reason.map_or_else(SongError::unavailable, SongError::Refused));
        }
    }
    let format = best_audio(response).ok_or_else(SongError::unavailable)?;
    let total: u64 =
        format.content_length.as_ref().and_then(|it| it.parse().ok()).filter(|&it| it > 0).ok_or_else(SongError::unavailable)?;
    let address = format.address().ok_or_else(|| SongError::Unreachable("the format has no address".into()))?;
    let mut url = match decipher(&player.runtime, address, &answer.session.version).await {
        Ok(url) => url,
        Err(error) => {
            players.discard(&player).await;
            return Err(unreachable(error));
        }
    };
    match token {
        Ok(token) => {
            url.query_pairs_mut().append_pair("pot", &token);
            if let Some(audio) = Stream::open(http, &url, total).await.map_err(unreachable)? {
                let player_response = describe(video_id, &format, total, total, response);
                return Ok(Song { audio, mime_type: format.mime_type, player_response });
            }
            tracing::warn!("YouTube did not accept the token for {video_id}");
            proofs.discard().await;
        }
        Err(error) => tracing::warn!("No token for {video_id}: {error}"),
    }
    let mut bytes = read_opening(http, &url, total).await.map_err(unreachable)?;
    if bytes.is_empty() {
        players.doubt(&player).await;
        let reason = "YouTube refused to send this song.";
        return Err(SongError::Refused(reason.into()));
    }
    if (bytes.len() as u64) < total && format.mime_type.contains("webm") {
        webm::forget_length(&mut bytes);
    }
    let player_response = describe(video_id, &format, bytes.len() as u64, total, response);
    Ok(Song { audio: Stream::complete(bytes.freeze()), mime_type: format.mime_type, player_response })
}

fn request(video_id: &str, signature_timestamp: u32) -> Map<String, Value> {
    let mut request = Map::new();
    request.insert("videoId".into(), video_id.into());
    request.insert("racyCheckOk".into(), true.into());
    request.insert("contentCheckOk".into(), true.into());
    request.insert(
        "playbackContext".into(),
        json!({
            "contentPlaybackContext": {
                "vis": 0, "splay": false, "lactMilliseconds": "-1", "signatureTimestamp": signature_timestamp,
            },
        }),
    );
    request
}

fn best_audio(response: &Value) -> Option<Format> {
    let formats = response["streamingData"]["adaptiveFormats"].as_array()?;
    formats
        .iter()
        .filter_map(|it| Format::deserialize(it).ok())
        .filter(|it| it.mime_type.starts_with("audio/"))
        // Of equals, the first
        .reduce(|best, it| if it.bitrate > best.bitrate { it } else { best })
}

/// Reads in order, as a player would, until the end or the first refusal. Fails only if nothing could be asked.
async fn read_opening(http: &Client, url: &Url, length: u64) -> Result<BytesMut, reqwest::Error> {
    let mut opening = BytesMut::new();
    for index in 0..length.div_ceil(CHUNK) as usize {
        match read_chunk(http, url, index, length).await {
            Ok(Some(chunk)) => opening.extend_from_slice(&chunk),
            Ok(None) => break,
            Err(error) if index == 0 => return Err(error),
            Err(_) => break,
        }
    }
    Ok(opening)
}

fn describe(video_id: &str, format: &Format, served: u64, total: u64, from: &Value) -> Value {
    let duration: Option<u64> = format.approx_duration_ms.as_ref().and_then(|it| it.parse().ok());
    let mut audio = Map::new();
    let mut set = |name: &str, value: Value| audio.insert(name.into(), value);
    set("itag", format.itag.into());
    set("mimeType", format.mime_type.clone().into());
    set("bitrate", format.bitrate.into());
    if let Some(loudness) = format.loudness_db {
        set("loudnessDb", loudness.into());
    }
    let itag = format.itag;
    let url = format!("/videoplayback?id={video_id}&itag={itag}&source=youtube");
    set("url", url.into());
    set("contentLength", served.to_string().into());
    if let Some(duration) = duration {
        set("approxDurationMs", duration.to_string().into());
        if served < total {
            let part = u128::from(duration) * u128::from(served) / u128::from(total);
            set("servedDurationMs", part.to_string().into());
        }
    }
    let mut details = Map::new();
    details.insert("videoId".into(), video_id.into());
    for name in ["title", "author"] {
        if let Some(value) = from["videoDetails"].get(name) {
            details.insert(name.into(), value.clone());
        }
    }
    if let Some(duration) = duration {
        let seconds = duration.saturating_add(500) / 1000;
        details.insert("lengthSeconds".into(), seconds.to_string().into());
    }
    json!({
        "playabilityStatus": { "status": "OK" },
        "streamingData": { "expiresInSeconds": "21540", "adaptiveFormats": [audio] },
        "videoDetails": details,
    })
}
