use serde_json::{Value, json};

use crate::build::atoms::text;
use crate::build::items::song_count;
use crate::{Playlist, token_field};

/// The listener's own playlists, each with whether all of the wanted songs are in it.
pub fn add_to_playlist_options(playlists: &[(Playlist, bool)]) -> Value {
    let options = playlists.iter().map(|(playlist, has_all)| {
        json!({ "playlistAddToOptionRenderer": {
            "playlistId": playlist.id,
            "title": text(&playlist.title),
            "shortBylineText": text(&song_count(playlist.count.unwrap_or_default())),
            "thumbnail": playlist.cover,
            "containsSelectedVideos": if *has_all { "ALL" } else { "NONE" },
        } })
    });
    json!({ "contents": [{ "addToPlaylistRenderer": { "playlists": options.collect::<Vec<_>>() } }] })
}

/// `None` if the entity isn't from one of our menus.
pub fn share_panel(entity: &str, origin: &str) -> Option<Value> {
    // Two slashes would lead to another site
    let path = token_field(Some(entity), "path").filter(|path| path.starts_with('/') && !path.starts_with("//"))?;
    let link = json!({ "copyLinkRenderer": { "shortUrl": format!("{origin}{path}") } });
    let panel = json!({ "contents": [{ "thirdPartyNetworkSection": { "copyLinkContainer": link } }] });
    Some(json!({ "actions": [{ "openPopupAction": { "popup": { "unifiedSharePanelRenderer": panel } } }] }))
}
