use serde_json::{Value, json};

use crate::build::atoms::{text, thumbnails};
use crate::build::items::song_count;
use crate::library::{Library, Target};
use crate::seed::{Track, album_by_playlist_id};
use crate::token::token_field;

pub fn add_to_playlist_options(library: &Library, target: Target) -> Value {
    let wanted: Vec<String> = match target {
        Target { video_id: Some(id), .. } => vec![id.into()],
        Target { playlist_id: Some(id), .. } => {
            let id_of = |track: &Track| track.video_id.clone();
            let album = || album_by_playlist_id(id).map(|album| album.tracks().iter().map(id_of).collect());
            let list = library.playlist(id).map(|list| list.tracks.iter().map(|track| id_of(track)).collect());
            list.or_else(album).unwrap_or_default()
        }
        Target { .. } => Vec::new(),
    };
    let options = library.own_playlists().into_iter().map(|playlist| {
        let has = |id: &String| playlist.tracks.iter().any(|track| track.video_id == *id);
        let all = !wanted.is_empty() && wanted.iter().all(has);
        json!({ "playlistAddToOptionRenderer": {
            "playlistId": playlist.id,
            "title": text(&playlist.title),
            "shortBylineText": text(&song_count(playlist.tracks.len())),
            "thumbnail": thumbnails(&playlist.id),
            "containsSelectedVideos": if all { "ALL" } else { "NONE" },
        } })
    });
    json!({ "contents": [{ "addToPlaylistRenderer": { "playlists": options.collect::<Vec<_>>() } }] })
}

pub fn share_panel(entity: &str, origin: &str) -> Option<Value> {
    // Two slashes would lead to another site
    let path = token_field(Some(entity), "path").filter(|path| path.starts_with('/') && !path.starts_with("//"))?;
    let link = json!({ "copyLinkRenderer": { "shortUrl": format!("{origin}{path}") } });
    let panel = json!({ "contents": [{ "thirdPartyNetworkSection": { "copyLinkContainer": link } }] });
    Some(json!({ "actions": [{ "openPopupAction": { "popup": { "unifiedSharePanelRenderer": panel } } }] }))
}
