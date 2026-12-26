use serde_json::{Value, json};

use crate::build::With;
use crate::build::atoms::{
    browse, bullets, button, cropped_thumb, icon, link, run, runs, shuffle_playlist, text, thumb, watch, watch_playlist,
};
use crate::build::containers::{chip, chips, message, section_list_with, shelf, shelf_with_more, tab};
use crate::build::items::{album_result, artist_result, artist_run, artist_shuffle_id, audience, playlist_result, song_result};
use crate::library::Library;
use crate::seed::{ALBUMS, ARTISTS, Album, Artist, PLAYLISTS, Playlist, TRACKS, Track};
use crate::strings::{fold, is_space, trim};
use crate::token::{encode_token, token_field};

struct Results {
    artists: Vec<&'static Artist>,
    albums: Vec<&'static Album>,
    tracks: Vec<&'static Track>,
    playlists: Vec<Playlist>,
}

/// Everything that has all the words, whatever their order.
fn find(library: &Library, query: &str) -> Results {
    let query = fold(query);
    let words: Vec<_> = query.split(is_space).filter(|word| !word.is_empty()).collect();
    let hit = |fields: &[&str]| {
        let haystack = fold(&fields.join(" "));
        !words.is_empty() && words.iter().all(|word| haystack.contains(word))
    };
    Results {
        artists: ARTISTS.iter().filter(|artist| hit(&[artist.name])).collect(),
        albums: ALBUMS.iter().filter(|album| hit(&[album.title, album.artist.name])).collect(),
        tracks: TRACKS.iter().filter(|track| hit(&[track.title, track.artist.name])).collect(),
        playlists: library
            .own_playlists()
            .into_iter()
            .chain(PLAYLISTS.iter().cloned())
            .filter(|playlist| hit(&[&playlist.title, &playlist.description]))
            .collect(),
    }
}

/// The big "Top result" card: an artist if the name matches, otherwise the first song.
fn top_result(library: &Library, results: &Results) -> Option<Value> {
    if let Some(artist) = results.artists.first() {
        let songs = results.tracks.iter().filter(|track| track.artist.id == artist.id).take(3);
        let shuffle = shuffle_playlist(&artist_shuffle_id(artist));
        let mix = watch_playlist(&format!("RDEM{}", artist.id));
        return Some(json!({ "musicCardShelfRenderer": {
            "thumbnail": cropped_thumb(&artist.id, true),
            "title": runs([artist_run(artist)]),
            "subtitle": bullets([run("Artist"), run(&audience(artist))]),
            "onTap": browse(&artist.id),
            "contents": songs.map(|track| song_result(library, track)).collect::<Vec<_>>(),
            "buttons": [
                button("Shuffle", shuffle, Some("MUSIC_SHUFFLE"), "STYLE_DARK_ON_WHITE"),
                button("Mix", mix, Some("MIX"), "STYLE_BLUE_TEXT"),
            ],
        } }));
    }
    let song = results.tracks.first()?;
    let play = watch(&song.video_id, None);
    Some(json!({ "musicCardShelfRenderer": {
        "thumbnail": thumb(&song.album.id),
        "title": runs([link(song.title, play.clone())]),
        "subtitle": bullets([run("Song"), artist_run(song.artist)]),
        "onTap": play,
        "buttons": [button("Play", play, Some("PLAY_ARROW"), "STYLE_DARK_ON_WHITE")],
    } }))
}

pub fn search(library: &Library, query: &str, params: Option<&str>) -> Value {
    let kind = token_field(params, "kind");
    let kind = kind.as_deref();
    let results = find(library, query);
    let rows: [(&str, Vec<Value>); 4] = [
        ("Songs", results.tracks.iter().map(|track| song_result(library, track)).collect()),
        ("Albums", results.albums.iter().map(|album| album_result(library, album)).collect()),
        ("Artists", results.artists.iter().map(|artist| artist_result(artist)).collect()),
        ("Playlists", results.playlists.iter().map(|playlist| playlist_result(library, playlist)).collect()),
    ];
    let link = |kind: Option<&str>| {
        let params = kind.map(|kind| encode_token(&json!({ "kind": kind })).into());
        json!({ "searchEndpoint": json!({ "query": query }).with("params", params) })
    };
    let header = chips(rows.iter().map(|(title, _)| chip(title, kind == Some(title), link(Some(title)), link(None))));

    let mut contents = Vec::new();
    if kind.is_none() {
        contents.extend(top_result(library, &results));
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
        contents.push(message(&format!("No results for “{query}”. Try an artist such as Gantry or Mira Okonedo.")));
    }
    let tab = tab(section_list_with(contents, Some(header), None));
    json!({ "contents": { "tabbedSearchResultsRenderer": { "tabs": [tab] } } })
}

pub fn suggestions(library: &Library, input: &str) -> Value {
    if fold(input).is_empty() {
        return json!({});
    }
    let results = find(library, input);
    let names = results.artists.iter().map(|artist| artist.name);
    let names = names.chain(results.albums.iter().map(|album| album.title));
    let names = names.chain(results.tracks.iter().map(|track| track.title));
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
    let artists = results.artists.iter().take(2).map(|artist| artist_result(artist));
    let songs = results.tracks.iter().take(2).map(|track| song_result(library, track));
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
