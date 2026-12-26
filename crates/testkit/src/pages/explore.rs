use std::cmp::Reverse;

use serde_json::{Value, json};

use crate::seed::{ALBUMS, ARTISTS, Album, Artist, Mood, PLAYLISTS, TRACKS, Track};
use crate::taste::Taste;
use avocado_library::build::atoms::{browse, browse_with, icon, text};
use avocado_library::build::containers::{Carousel, carousel, grid, section_list, shelf, single_column};
use avocado_library::build::items::{album_card, artist_card, playlist_card, track_row};
use avocado_library::{encode_token, token_field};

fn newest() -> Vec<&'static Album> {
    let mut albums: Vec<_> = ALBUMS.iter().collect();
    albums.sort_by_key(|album| Reverse(album.year));
    albums
}

fn charting() -> Vec<&'static Track> {
    let mut tracks: Vec<_> = TRACKS.iter().collect();
    tracks.sort_by_key(|track| Reverse(track.plays));
    tracks
}

fn nav(title: &str, icon_type: &str, browse_id: &str) -> Value {
    json!({ "musicNavigationButtonRenderer": {
        "buttonText": text(title), "iconStyle": { "icon": icon(icon_type) }, "clickCommand": browse(browse_id),
    } })
}

pub fn explore(taste: &Taste) -> Value {
    single_column(section_list(vec![
        json!({ "gridRenderer": { "items": [
            nav("New releases", "MUSIC_NEW_RELEASE", "FEmusic_new_releases"),
            nav("Charts", "TRENDING_UP", "FEmusic_charts"),
            nav("Moods & genres", "STICKER_EMOTICON", "FEmusic_moods_and_genres"),
        ] } }),
        Carousel {
            title: "New albums",
            contents: newest().into_iter().take(8).map(|album| album_card(&taste.marks, album)).collect(),
            more: Some(browse("FEmusic_new_releases")),
            ..Default::default()
        }
        .build(),
        Carousel {
            title: "Moods & genres",
            contents: Mood::ALL.map(mood_button).into(),
            more: Some(browse("FEmusic_moods_and_genres")),
            per_column: Some(2),
            ..Default::default()
        }
        .build(),
        Carousel {
            title: "Trending",
            contents: charting().into_iter().take(12).map(|track| track_row(&taste.marks, track, None, true)).collect(),
            more: Some(browse("FEmusic_charts")),
            per_column: Some(4),
            ..Default::default()
        }
        .build(),
    ]))
}

pub fn new_releases(taste: &Taste) -> Value {
    let albums = newest().into_iter().map(|album| album_card(&taste.marks, album));
    single_column(section_list(vec![grid("New releases", albums)]))
}

pub fn charts(taste: &Taste) -> Value {
    let mut artists: Vec<_> = ARTISTS.iter().collect();
    artists.sort_by(|a, b| listeners(b).total_cmp(&listeners(a)));
    let songs = charting().into_iter().take(20).map(|track| track_row(&taste.marks, track, None, false));
    single_column(section_list(vec![
        shelf("Top songs", songs),
        carousel("Top artists", artists.into_iter().map(|artist| artist_card(artist))),
    ]))
}

/// "5.8M" and "940K" in thousands.
fn listeners(artist: &Artist) -> f64 {
    let (number, scale) = match artist.listeners.strip_suffix('M') {
        Some(millions) => (millions, 1000.0),
        None => (artist.listeners.trim_end_matches('K'), 1.0),
    };
    number.parse::<f64>().unwrap_or_default() * scale
}

pub fn mood_button(mood: Mood) -> Value {
    let params = encode_token(&json!({ "mood": mood.key() }));
    json!({ "musicNavigationButtonRenderer": {
        "buttonText": text(mood.title()),
        "solid": { "leftStripeColor": mood.color() },
        "clickCommand": browse_with("FEmusic_moods_and_genres_category", Some(params)),
    } })
}

pub fn mood_index() -> Value {
    single_column(section_list(vec![grid("Moods & genres", Mood::ALL.map(mood_button))]))
}

pub fn mood_category(taste: &Taste, params: Option<&str>) -> Option<Value> {
    let mood = Mood::from_key(&token_field(params, "mood")?)?;
    let playlists = PLAYLISTS.iter().filter(|playlist| playlist.moods.contains(&mood));
    let albums = ALBUMS.iter().filter(|album| album.artist.moods.contains(&mood));
    let artists = ARTISTS.iter().filter(|artist| artist.moods.contains(&mood));
    Some(single_column(section_list(vec![
        carousel(&format!("{} playlists", mood.title()), playlists.map(|playlist| playlist_card(&taste.marks, playlist))),
        carousel("Albums", albums.map(|album| album_card(&taste.marks, album))),
        carousel("Artists", artists.map(|artist| artist_card(artist))),
    ])))
}
