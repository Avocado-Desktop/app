use serde_json::{Value, json};

use super::With;
use crate::strings::encode_uri_component;

pub fn run(text: &str) -> Value {
    json!({ "text": text })
}

/// A run that leads somewhere.
pub fn link(text: &str, endpoint: Value) -> Value {
    json!({ "text": text, "navigationEndpoint": endpoint })
}

pub fn runs(runs: impl IntoIterator<Item = Value>) -> Value {
    json!({ "runs": runs.into_iter().collect::<Vec<_>>() })
}

pub fn text(value: &str) -> Value {
    runs([run(value)])
}

/// Joins runs with the bullet separator, which the real format also sends as its own run.
pub fn bullets(parts: impl IntoIterator<Item = Value>) -> Value {
    runs(parts.into_iter().enumerate().flat_map(|(i, part)| (i > 0).then(|| run(" • ")).into_iter().chain([part])))
}

pub fn label(value: &str) -> Value {
    json!({ "accessibilityData": { "label": value } })
}

pub fn icon(icon_type: &str) -> Value {
    json!({ "iconType": icon_type })
}

const PAGE_TYPES: [(&str, &str); 5] = [
    ("VL", "MUSIC_PAGE_TYPE_PLAYLIST"),
    ("MPREb", "MUSIC_PAGE_TYPE_ALBUM"),
    ("UC", "MUSIC_PAGE_TYPE_ARTIST"),
    ("MPLYt", "MUSIC_PAGE_TYPE_TRACK_LYRICS"),
    ("MPTRt", "MUSIC_PAGE_TYPE_TRACK_RELATED"),
];

pub fn browse(browse_id: &str) -> Value {
    browse_with(browse_id, None)
}

pub fn browse_with(browse_id: &str, params: Option<String>) -> Value {
    let configs = PAGE_TYPES
        .iter()
        .find(|(prefix, _)| browse_id.starts_with(prefix))
        .map(|(_, page_type)| json!({ "browseEndpointContextMusicConfig": { "pageType": page_type } }));
    let endpoint =
        json!({ "browseId": browse_id }).with("params", params.map(Value::from)).with("browseEndpointContextSupportedConfigs", configs);
    json!({ "browseEndpoint": endpoint })
}

/// The value YouTube Music itself sends for "shuffle".
pub const SHUFFLE: &str = "wAEB8gECGAE%3D";

pub fn watch(video_id: &str, playlist_id: Option<&str>) -> Value {
    json!({ "watchEndpoint": json!({ "videoId": video_id }).with("playlistId", playlist_id.map(Value::from)) })
}

pub fn watch_playlist(playlist_id: &str) -> Value {
    json!({ "watchPlaylistEndpoint": { "playlistId": playlist_id } })
}

pub fn shuffle_playlist(playlist_id: &str) -> Value {
    json!({ "watchPlaylistEndpoint": { "playlistId": playlist_id, "params": SHUFFLE } })
}

pub fn pinned() -> Value {
    json!({ "musicInlineBadgeRenderer": { "icon": icon("KEEP"), "accessibilityData": label("Pinned") } })
}

pub fn thumbnails(seed: &str) -> Value {
    let url = format!("/img/{}.svg", encode_uri_component(seed));
    let sizes = [226, 544].map(|size| json!({ "url": url, "width": size, "height": size }));
    json!({ "thumbnails": sizes })
}

pub fn thumb(seed: &str) -> Value {
    cropped_thumb(seed, false)
}

pub fn cropped_thumb(seed: &str, circle: bool) -> Value {
    json!({ "musicThumbnailRenderer": {
        "thumbnail": thumbnails(seed),
        "thumbnailCrop": if circle { "MUSIC_THUMBNAIL_CROP_CIRCLE" } else { "MUSIC_THUMBNAIL_CROP_UNSPECIFIED" },
        "thumbnailScale": "MUSIC_THUMBNAIL_SCALE_ASPECT_FILL",
    } })
}

pub fn button(title: &str, endpoint: Value, icon_type: Option<&str>, style: &str) -> Value {
    let button =
        json!({ "style": style, "text": text(title) }).with("icon", icon_type.map(icon)).with("navigationEndpoint", Some(endpoint));
    json!({ "buttonRenderer": button })
}

pub fn play_button(name: &str, endpoint: Value) -> Value {
    json!({ "musicPlayButtonRenderer": {
        "playNavigationEndpoint": endpoint,
        "playIcon": icon("PLAY_ARROW"),
        "pauseIcon": icon("PAUSE"),
        "accessibilityPlayData": label(&format!("Play {name}")),
        "accessibilityPauseData": label(&format!("Pause {name}")),
    } })
}

/// `position` is `BOTTOM_RIGHT` or `CENTERED`.
pub fn overlay(name: &str, endpoint: Value, position: &str) -> Value {
    json!({ "musicItemThumbnailOverlayRenderer": {
        "content": play_button(name, endpoint),
        "contentPosition": format!("MUSIC_ITEM_THUMBNAIL_OVERLAY_CONTENT_POSITION_{position}"),
        "displayStyle": "MUSIC_ITEM_THUMBNAIL_OVERLAY_DISPLAY_STYLE_HOVER",
    } })
}
