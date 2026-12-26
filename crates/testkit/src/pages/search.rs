use serde_json::{Value, json};

use crate::seed::{ALBUMS, ARTISTS, Album, Artist, PLAYLISTS, TRACKS, Track};
use crate::taste::Taste;
use avocado_library::build::With;
use avocado_library::build::atoms::{
    browse, bullets, button, cropped_thumb, icon, link, run, runs, shuffle_playlist, text, thumb, watch, watch_playlist,
};
use avocado_library::build::containers::{chip, chips, message, section_list_with, shelf, shelf_with_more, tab};
use avocado_library::build::items::{album_result, artist_result, artist_shuffle_id, playlist_result, song_result};
use avocado_library::strings::{fold, is_space, trim};
use avocado_library::{Playlist, encode_token, token_field};

struct Results {
    artists: Vec<&'static Artist>,
    albums: Vec<&'static Album>,
    tracks: Vec<&'static Track>,
    playlists: Vec<Playlist>,
}

/// Everything that has all the words, whatever their order.
fn find(taste: &Taste, query: &str) -> Results {
    let query = fold(query);
    let words: Vec<_> = query.split(is_space).filter(|word| !word.is_empty()).collect();
    let hit = |fields: &[&str]| {
        let haystack = fold(&fields.join(" "));
        !words.is_empty() && words.iter().all(|word| haystack.contains(word))
    };
    Results {
        artists: ARTISTS.iter().filter(|artist| hit(&[&artist.name])).collect(),
        albums: ALBUMS.iter().filter(|album| hit(&[&album.title, &album.artist.name])).collect(),
        tracks: TRACKS.iter().filter(|track| hit(&[&track.title, &track.artist.name])).collect(),
        playlists: taste
            .own_playlists()
            .into_iter()
            .map(|(playlist, _)| playlist)
            .chain(PLAYLISTS.iter().map(|playlist| (**playlist).clone()))
            .filter(|playlist| hit(&[&playlist.title, &playlist.description]))
            .collect(),
    }
}

/// The big "Top result" card: an artist if the name matches, otherwise the first song.
fn top_result(taste: &Taste, results: &Results) -> Option<Value> {
    if let Some(artist) = results.artists.first() {
        let songs = results.tracks.iter().filter(|track| track.artist.id == artist.id).take(3);
        let shuffle = shuffle_playlist(&artist_shuffle_id(artist));
        let mix = watch_playlist(&format!("RDEM{}", artist.id));
        return Some(json!({ "musicCardShelfRenderer": {
            "thumbnail": cropped_thumb(&artist.cover, true),
            "title": runs([link(&artist.name, browse(&artist.id))]),
            "subtitle": bullets(["Artist"].into_iter().chain(artist.audience.as_deref()).map(run)),
            "onTap": browse(&artist.id),
            "contents": songs.map(|track| song_result(&taste.marks, track)).collect::<Vec<_>>(),
            "buttons": [
                button("Shuffle", shuffle, Some("MUSIC_SHUFFLE"), "STYLE_DARK_ON_WHITE"),
                button("Mix", mix, Some("MIX"), "STYLE_BLUE_TEXT"),
            ],
        } }));
    }
    let song = results.tracks.first()?;
    let play = watch(&song.video_id, None);
    Some(json!({ "musicCardShelfRenderer": {
        "thumbnail": thumb(&song.cover),
        "title": runs([link(&song.title, play.clone())]),
        "subtitle": bullets([run("Song"), link(&song.artist.name, browse(&song.artist.id))]),
        "onTap": play,
        "buttons": [button("Play", play, Some("PLAY_ARROW"), "STYLE_DARK_ON_WHITE")],
    } }))
}

pub fn search(taste: &Taste, query: &str, params: Option<&str>) -> Value {
    let kind = token_field(params, "kind");
    let kind = kind.as_deref();
    let results = find(taste, query);
    let rows: [(&str, Vec<Value>); 4] = [
        ("Songs", results.tracks.iter().map(|track| song_result(&taste.marks, track)).collect()),
        ("Albums", results.albums.iter().map(|album| album_result(&taste.marks, album)).collect()),
        ("Artists", results.artists.iter().map(|artist| artist_result(artist)).collect()),
        ("Playlists", results.playlists.iter().map(|playlist| playlist_result(&taste.marks, playlist)).collect()),
    ];
    let link = |kind: Option<&str>| {
        let params = kind.map(|kind| encode_token(&json!({ "kind": kind })).into());
        json!({ "searchEndpoint": json!({ "query": query }).with("params", params) })
    };
    let header = chips(rows.iter().map(|(title, _)| chip(title, kind == Some(title), link(Some(title)), link(None))));

    let mut contents = Vec::new();
    if kind.is_none() {
        contents.extend(top_result(taste, &results));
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

pub fn suggestions(taste: &Taste, input: &str) -> Value {
    if fold(input).is_empty() {
        return json!({});
    }
    let results = find(taste, input);
    let names = results.artists.iter().map(|artist| artist.name.as_str());
    let names = names.chain(results.albums.iter().map(|album| album.title.as_str()));
    let names = names.chain(results.tracks.iter().map(|track| track.title.as_str()));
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
    let songs = results.tracks.iter().take(2).map(|track| song_result(&taste.marks, track));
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
