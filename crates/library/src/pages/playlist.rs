use serde_json::{Value, json};

use crate::build::With;
use crate::build::atoms::{bullets, button, play_button, run, text, thumb, watch_playlist};
use crate::build::containers::{message, section_list, tab};
use crate::build::items::{song_count, track_row};
use crate::build::menus::{playlist_menu, save_toggle};
use crate::{Marks, Playlist, PlaylistKind, Song};

/// How many songs, and how long they take.
pub fn size<'a>(songs: impl ExactSizeIterator<Item = &'a Song>) -> Value {
    let count = song_count(songs.len());
    let seconds: u32 = songs.filter_map(|song| song.seconds).sum();
    bullets([run(&count), run(&format!("{} minutes", (seconds + 30) / 60))])
}

/// A page with its header beside its contents.
pub fn header_page(header: &Value, contents: &Value, cover: &Value) -> Value {
    json!({
        "contents": { "twoColumnBrowseResultsRenderer": {
            "tabs": [tab(section_list(vec![json!({ "musicResponsiveHeaderRenderer": header })]))],
            "secondaryContents": contents,
        } },
        "background": thumb(cover),
    })
}

pub fn description(value: &str) -> Value {
    json!({ "musicDescriptionShelfRenderer": { "description": text(value) } })
}

pub fn playlist(marks: &Marks, playlist: &Playlist, songs: &[Song]) -> Value {
    let id = playlist.id.as_str();
    let mut buttons = Vec::new();
    match playlist.kind {
        PlaylistKind::Liked => {}
        PlaylistKind::Own => {
            let edit = json!({ "playlistEditorEndpoint": { "playlistId": id } });
            buttons.push(button("Edit", edit, Some("EDIT"), "STYLE_MONO_ICON"));
        }
        PlaylistKind::Other => buttons.push(save_toggle(marks, id)),
    }
    if !songs.is_empty() {
        buttons.push(play_button(&playlist.title, watch_playlist(id)));
    }
    buttons.push(playlist_menu(marks, playlist));

    let header = json!({
        "thumbnail": thumb(&playlist.cover),
        "title": text(&playlist.title),
        "subtitle": text("Playlist"),
        "secondSubtitle": size(songs.iter()),
    })
    .with("description", (!playlist.description.is_empty()).then(|| description(&playlist.description)))
    .with("buttons", Some(buttons.into()));

    let contents = if !songs.is_empty() {
        let rows: Vec<_> = songs.iter().map(|song| track_row(marks, song, Some(id), true)).collect();
        json!({ "musicPlaylistShelfRenderer": {
            "playlistId": id, "collapsedItemCount": rows.len(), "contents": rows,
        } })
    } else if playlist.kind == PlaylistKind::Liked {
        message("No liked songs yet. Tap the thumbs up on a song to add it here.")
    } else {
        message("This playlist is empty. Use “Save to playlist” in any song’s menu to fill it.")
    };
    header_page(&header, &section_list(vec![contents]), &playlist.cover)
}
