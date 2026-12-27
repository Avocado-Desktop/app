use serde_json::{Value, json};

use crate::build::With;
use crate::build::atoms::{
    browse, bullets, button, cropped_thumb, icon, link, run, runs, shuffle_playlist, text, thumb, watch, watch_playlist,
};
use crate::build::containers::{chip, chips, message, section_list_with, shelf, shelf_with_more, tab};
use crate::build::items::{album_result, artist_result, artist_shuffle_id, link_run, playlist_result, song_result};
use crate::strings::trim;
use crate::{Album, Artist, Marks, Playlist, Song, encode_token, token_field};

/// What was found, best first.
#[derive(Debug, Default)]
pub struct Results {
    pub artists: Vec<Artist>,
    pub albums: Vec<Album>,
    pub songs: Vec<Song>,
    pub playlists: Vec<Playlist>,
}

/// The big "Top result" card: an artist if the name matches, otherwise the first song.
fn top_result(marks: &Marks, results: &Results) -> Option<Value> {
    if let Some(artist) = results.artists.first() {
        let by_them = |song: &&Song| song.artists.iter().any(|by| by.id.as_ref() == Some(&artist.id));
        let songs = results.songs.iter().filter(by_them).take(3);
        let shuffle = shuffle_playlist(&artist_shuffle_id(artist));
        let mix = watch_playlist(&format!("RDEM{}", artist.id));
        return Some(json!({ "musicCardShelfRenderer": {
            "thumbnail": cropped_thumb(&artist.cover, true),
            "title": runs([link(&artist.name, browse(&artist.id))]),
            "subtitle": bullets(["Artist"].into_iter().chain(artist.audience.as_deref()).map(run)),
            "onTap": browse(&artist.id),
            "contents": songs.map(|song| song_result(marks, song)).collect::<Vec<_>>(),
            "buttons": [
                button("Shuffle", shuffle, Some("MUSIC_SHUFFLE"), "STYLE_DARK_ON_WHITE"),
                button("Mix", mix, Some("MIX"), "STYLE_BLUE_TEXT"),
            ],
        } }));
    }
    let song = results.songs.first()?;
    let play = watch(&song.video_id, None);
    Some(json!({ "musicCardShelfRenderer": {
        "thumbnail": thumb(&song.cover),
        "title": runs([link(&song.title, play.clone())]),
        "subtitle": bullets([run("Song")].into_iter().chain(song.artists.first().map(link_run))),
        "onTap": play,
        "buttons": [button("Play", play, Some("PLAY_ARROW"), "STYLE_DARK_ON_WHITE")],
    } }))
}

/// The kind that a filter of [`search`] is for: "Songs", "Albums", "Artists" or "Playlists".
pub fn search_filter(params: Option<&str>) -> Option<String> {
    token_field(params, "kind")
}

/// `tip`: what to try if nothing was found.
pub fn search(marks: &Marks, results: &Results, query: &str, params: Option<&str>, tip: &str) -> Value {
    let kind = search_filter(params);
    let kind = kind.as_deref();
    let rows: [(&str, Vec<Value>); 4] = [
        ("Songs", results.songs.iter().map(|song| song_result(marks, song)).collect()),
        ("Albums", results.albums.iter().map(|album| album_result(marks, album)).collect()),
        ("Artists", results.artists.iter().map(artist_result).collect()),
        ("Playlists", results.playlists.iter().map(|playlist| playlist_result(marks, playlist)).collect()),
    ];
    let link = |kind: Option<&str>| {
        let params = kind.map(|kind| encode_token(&json!({ "kind": kind })).into());
        json!({ "searchEndpoint": json!({ "query": query }).with("params", params) })
    };
    let header = chips(rows.iter().map(|(title, _)| chip(title, kind == Some(title), link(Some(title)), link(None))));

    let mut contents = Vec::new();
    if kind.is_none() {
        contents.extend(top_result(marks, results));
    }
    for (title, rows) in rows {
        if rows.is_empty() || kind.is_some_and(|kind| kind != title) {
            continue;
        }
        contents.push(if kind.is_some() || rows.len() <= 4 {
            shelf(title, rows)
        } else {
            shelf_with_more(title, &rows[..4], "Show all", link(Some(title)))
        });
    }
    if contents.is_empty() {
        contents.push(message(&format!("No results for “{query}”. {tip}")));
    }
    let tab = tab(section_list_with(contents, Some(header), None));
    json!({ "contents": { "tabbedSearchResultsRenderer": { "tabs": [tab] } } })
}

pub fn suggestions(marks: &Marks, results: &Results, input: &str) -> Value {
    let names = results.artists.iter().map(|artist| artist.name.as_str());
    let names = names.chain(results.albums.iter().map(|album| album.title.as_str()));
    let names = names.chain(results.songs.iter().map(|song| song.title.as_str()));
    let mut titles: Vec<&str> = Vec::new();
    for name in names {
        if titles.len() < 5 && !titles.contains(&name) {
            titles.push(name);
        }
    }
    let suggestions = titles.iter().map(|title| {
        json!({ "searchSuggestionRenderer": {
            "suggestion": highlight(title, trim(input)),
            "navigationEndpoint": { "searchEndpoint": { "query": title } },
            "icon": icon("SEARCH"),
        } })
    });
    let artists = results.artists.iter().take(2).map(artist_result);
    let songs = results.songs.iter().take(2).map(|song| song_result(marks, song));
    let sections: Vec<_> = [suggestions.collect::<Vec<_>>(), artists.chain(songs).collect()]
        .into_iter()
        .filter(|contents| !contents.is_empty())
        .map(|contents| json!({ "searchSuggestionsSectionRenderer": { "contents": contents } }))
        .collect();
    json!({ "contents": sections })
}

/// The title with the part that was typed in bold. Accents have to match here, unlike in the search itself.
fn highlight(title: &str, typed: &str) -> Value {
    let lower = title.to_lowercase();
    let Some(at) = lower.find(&typed.to_lowercase()) else { return text(title) };
    // Counted in characters, because a letter may take a different number of bytes in the other case
    let start = lower[..at].chars().count();
    let end = start + typed.chars().count();
    let part = |from: usize, to: usize| title.chars().skip(from).take(to - from).collect::<String>();
    let bold = json!({ "text": part(start, end), "bold": true });
    let parts = [run(&part(0, start)), bold, run(&part(end, usize::MAX))];
    runs(parts.into_iter().filter(|run| run["text"] != ""))
}
