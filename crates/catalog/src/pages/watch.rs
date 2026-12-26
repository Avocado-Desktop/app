//! The two lazy tabs of the player page. Their browse ids come from the `next` response.

use serde_json::{Value, json};

use super::next::related;
use crate::build::atoms::{browse, text};
use crate::build::containers::{Carousel, carousel, section_list};
use crate::build::items::{album_card, artist_card, playlist_card, radio_id, track_row};
use crate::library::Library;
use crate::lyrics::lyrics;
use crate::seed::{ARTISTS, PLAYLISTS, Track, track_by_id};

/// `None` for a song without words.
pub fn lyrics_id(track: &Track) -> Option<String> {
    lyrics(track.title).map(|_| format!("MPLYt_{}", track.video_id))
}

pub fn related_id(track: &Track) -> String {
    format!("MPTRt_{}", track.video_id)
}

pub fn lyrics_page(video_id: &str) -> Option<Value> {
    let track = track_by_id(video_id)?;
    let shelf = json!({ "musicDescriptionShelfRenderer": {
        "description": text(lyrics(track.title)?),
        "maxCollapsedLines": 0,
        "footer": text(&format!("Source: {}", track.artist.name)),
    } });
    Some(json!({ "contents": section_list(vec![shelf]) }))
}

pub fn related_page(library: &Library, video_id: &str) -> Option<Value> {
    let track = track_by_id(video_id)?;
    let artist = track.artist;
    let songs = related(track, "").into_iter().take(12);
    let playlists = PLAYLISTS.iter().filter(|playlist| artist.shares_mood(playlist.moods));
    let similar = ARTISTS.iter().filter(|other| other.id != artist.id && artist.shares_mood(other.moods));
    let sections = vec![
        Carousel {
            title: "You might also like",
            contents: songs.map(|song| track_row(library, song, Some(&radio_id(song)), true)).collect(),
            per_column: Some(4),
            ..Default::default()
        }
        .build(),
        carousel("Recommended playlists", playlists.map(|playlist| playlist_card(library, playlist))),
        carousel("Similar artists", similar.map(artist_card)),
        Carousel {
            title: artist.name,
            contents: artist.albums().map(|album| album_card(library, album)).collect(),
            strapline: Some("More from"),
            more: Some(browse(&artist.id)),
            ..Default::default()
        }
        .build(),
        json!({ "musicDescriptionShelfRenderer": {
            "header": text("About the artist"), "description": text(artist.bio),
        } }),
    ];
    Some(json!({ "contents": section_list(sections) }))
}
