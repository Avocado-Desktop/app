use serde_json::{Value, json};

use super::{header_page, size};
use crate::build::atoms::{browse, bullets, play_button, run, runs, text, thumb, watch_playlist};
use crate::build::containers::{Carousel, section_list};
use crate::build::items::{album_card, album_track_row, artist_runs};
use crate::build::menus::{album_menu, save_toggle};
use crate::{Album, Marks, Song};

/// `songs` with how often each was played, such as "45M plays". `others`: more from its artist.
pub fn album(marks: &Marks, album: &Album, songs: &[(Song, String)], others: &[Album]) -> Value {
    let header = json!({
        "thumbnail": thumb(&album.cover),
        "title": text(&album.title),
        "subtitle": bullets(["Album"].into_iter().chain(album.year.as_deref()).map(run)),
        "straplineTextOne": runs(artist_runs(&album.artists)),
        "secondSubtitle": size(songs.iter().map(|(song, _)| song)),
        "buttons": [
            save_toggle(marks, &album.playlist_id),
            play_button(&album.title, watch_playlist(&album.playlist_id)),
            album_menu(marks, album),
        ],
    });
    let rows = songs.iter().zip(1..).map(|((song, plays), i)| album_track_row(marks, song, &album.playlist_id, plays, i));
    let mut contents = vec![json!({ "musicShelfRenderer": { "contents": rows.collect::<Vec<_>>() } })];
    if let Some(artist) = album.artists.first().filter(|_| !others.is_empty()) {
        let title = format!("More from {}", artist.name);
        let cards = others.iter().map(|other| album_card(marks, other)).collect();
        contents.push(Carousel { title: &title, contents: cards, more: artist.id.as_deref().map(browse), ..Default::default() }.build());
    }
    header_page(&header, &section_list(contents), &album.cover)
}
