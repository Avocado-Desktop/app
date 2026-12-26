use serde_json::{Value, json};

use crate::build::atoms::thumbnails;
use crate::seed::Track;
use crate::song::{BITRATE, Song};
use crate::strings::encode_uri_component;
use crate::synth::RATE;

/// A song of the catalog, with the address of its audio like the real response has.
pub fn player(track: &Track, song: &Song) -> Value {
    let id = track.video_id.as_str();
    let loudness_db = song.loudness_db();
    json!({
        "playabilityStatus": { "status": "OK" },
        "streamingData": {
            "expiresInSeconds": "21540",
            "adaptiveFormats": [{
                "itag": 1, // PCM has no itag of its own
                "url": format!("/videoplayback?id={}&itag=1&source=avocado", encode_uri_component(id)),
                "mimeType": "audio/wav; codecs=\"1\"",
                "bitrate": BITRATE,
                "contentLength": song.len().to_string(),
                "approxDurationMs": (track.seconds * 1000).to_string(),
                "audioQuality": "AUDIO_QUALITY_MEDIUM",
                "audioSampleRate": RATE.to_string(),
                "audioChannels": 2,
                "loudnessDb": loudness_db,
            }],
        },
        "playerConfig": { "audioConfig": { "loudnessDb": loudness_db } },
        "videoDetails": {
            "videoId": id,
            "title": track.title,
            "lengthSeconds": track.seconds.to_string(),
            "author": track.artist.name,
            "thumbnail": thumbnails(&track.album.id),
        },
    })
}
