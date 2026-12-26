use serde_json::{Value, json};

use crate::build::With;
use crate::build::atoms::{browse, button, icon, pinned, play_button, text, watch_playlist};
use crate::library::{LIKED_ID, Library};
use crate::seed::Playlist;

fn entry(title: &str, icon_type: &str, browse_id: &str) -> Value {
    json!({ "guideEntryRenderer": {
        "navigationEndpoint": browse(browse_id),
        "icon": icon(icon_type),
        "formattedTitle": text(title),
        "isPrimary": true,
    } })
}

fn playlist_entry(library: &Library, playlist: &Playlist) -> Value {
    let play = || play_button(&playlist.title, watch_playlist(&playlist.id));
    let entry = json!({
        "navigationEndpoint": browse(&format!("VL{}", playlist.id)),
        "formattedTitle": text(&playlist.title),
        "formattedSubtitle": text(library.owner_of(&playlist.id)),
    })
    .with("subtitleBadges", (playlist.id == LIKED_ID).then(|| json!([pinned()])))
    .with("mouseOverButton", (!playlist.tracks.is_empty()).then(play));
    json!({ "guideEntryRenderer": entry })
}

/// The side bar.
pub fn guide(library: &Library) -> Value {
    let new_playlist = button("New playlist", json!({ "createPlaylistEndpoint": {} }), Some("ADD"), "STYLE_SECONDARY");
    let playlists: Vec<_> = library.playlists().iter().map(|playlist| playlist_entry(library, playlist)).collect();
    json!({ "items": [
        { "guideSectionRenderer": { "items": [
            entry("Home", "TAB_HOME", "FEmusic_home"),
            entry("Explore", "TAB_EXPLORE", "FEmusic_explore"),
            entry("Library", "TAB_BOOKMARK", "FEmusic_library_landing"),
        ] } },
        { "guideSectionRenderer": {
            "header": { "guideSectionButtonListHeaderRenderer": { "buttons": [new_playlist] } },
            "items": playlists,
        } },
    ] })
}
