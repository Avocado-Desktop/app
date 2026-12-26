//! The two lazy tabs of the player page. Their browse ids come from the `next` response.

use serde_json::{Value, json};

use super::next::related;
use crate::lyrics::lyrics;
use crate::seed::{ARTISTS, PLAYLISTS, Track, track_by_id};
use crate::taste::Taste;
use avocado_library::build::atoms::{browse, text};
use avocado_library::build::containers::{Carousel, carousel, section_list};
use avocado_library::build::items::{album_card, artist_card, playlist_card, radio_id, track_row};

/// Whose lyrics have no times, as happens on YouTube too.
const UNTIMED: &str = "Lucía Ferrán";

/// `None` for a song without words.
pub fn lyrics_id(track: &Track) -> Option<String> {
    lyrics(&track.title).map(|_| format!("MPLYt_{}", track.video_id))
}

pub fn related_id(track: &Track) -> String {
    format!("MPTRt_{}", track.video_id)
}

pub fn lyrics_page(video_id: &str) -> Option<Value> {
    let track = track_by_id(video_id)?;
    let words = lyrics(&track.title)?;
    let source = format!("Source: {}", track.artist.name);
    if track.artist.name != UNTIMED {
        let data = json!({ "timedLyricsData": timed(words, f64::from(track.seconds)), "sourceMessage": source });
        let model = json!({ "timedLyricsModel": { "lyricsData": data } });
        return Some(json!({ "contents": { "elementRenderer": { "newElement": { "type": { "componentType": { "model": model } } } } } }));
    }
    let shelf = json!({ "musicDescriptionShelfRenderer": {
        "description": text(words),
        "maxCollapsedLines": 0,
        "footer": text(&source),
    } });
    Some(json!({ "contents": section_list(vec![shelf]) }))
}

/// Nobody sings these songs, so the lines are spread over them by their length.
fn timed(words: &str, seconds: f64) -> Vec<Value> {
    let weight = |line: &str| (line.chars().count() + 12) as f64;
    let total: f64 = words.lines().map(weight).sum();
    let mut at = seconds * 0.05;
    let mut lines = vec![];
    for line in words.lines() {
        let end = at + weight(line) / total * seconds * 0.9;
        // An empty line is a pause between verses
        if !line.is_empty() {
            let time = |seconds: f64| ((seconds * 1000.).round() as u64).to_string();
            lines.push(json!({ "lyricLine": line, "cueRange": { "startTimeMilliseconds": time(at), "endTimeMilliseconds": time(end) } }));
        }
        at = end;
    }
    lines
}

pub fn related_page(taste: &Taste, video_id: &str) -> Option<Value> {
    let track = track_by_id(video_id)?;
    let artist = track.artist;
    let songs = related(track, "").into_iter().take(12);
    let playlists = PLAYLISTS.iter().filter(|playlist| artist.shares_mood(playlist.moods));
    let similar = ARTISTS.iter().filter(|other| other.id != artist.id && artist.shares_mood(other.moods));
    let sections = vec![
        Carousel {
            title: "You might also like",
            contents: songs.map(|song| track_row(&taste.marks, song, Some(&radio_id(&song.video_id)), true)).collect(),
            per_column: Some(4),
            ..Default::default()
        }
        .build(),
        carousel("Recommended playlists", playlists.map(|playlist| playlist_card(&taste.marks, playlist))),
        carousel("Similar artists", similar.map(|artist| artist_card(artist))),
        Carousel {
            title: &artist.name,
            contents: artist.albums().map(|album| album_card(&taste.marks, album)).collect(),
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
