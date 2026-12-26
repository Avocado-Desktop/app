use std::borrow::Cow;
use std::cmp::Reverse;

use serde_json::{Value, json};

use super::watch::{lyrics_id, related_id};
use crate::build::With;
use crate::build::atoms::{SHUFFLE, browse, icon, text, watch, watch_playlist};
use crate::build::containers::chips;
use crate::build::items::{queue_item, radio_id};
use crate::library::{Library, Target};
use crate::seed::{Mood, TRACKS, Track, album_by_playlist_id, artist_by_id, hash, track_by_id};
use crate::token::{decode_token, encode_token, token_field};

const RADIO_PAGE: usize = 20;

/// Songs with a name, from any kind of id that stands for some.
struct List {
    title: String,
    tracks: Vec<&'static Track>,
}

/// Every other track, most alike first; `salt` varies the order between rounds.
pub fn related(track: &Track, salt: &str) -> Vec<&'static Track> {
    let overlap = |other: &Track| track.artist.moods.iter().filter(|mood| other.artist.moods.contains(mood)).count();
    let mut tracks: Vec<_> = TRACKS.iter().filter(|other| other.video_id != track.video_id && overlap(other) > 0).collect();
    tracks.sort_by_cached_key(|other| (Reverse(overlap(other)), hash(&format!("{salt}{}{}", track.video_id, other.video_id))));
    tracks
}

/// `filter` is a mood or one of the names in `radio_chips`; an unknown one lets everything through.
fn radio_tracks(seed: &Track, round: u64, filter: Option<&str>) -> Vec<&'static Track> {
    let mood = filter.and_then(Mood::from_key);
    let pool = match mood {
        Some(_) => TRACKS.iter().filter(|track| track.video_id != seed.video_id).collect(),
        None => related(seed, &round.to_string()),
    };
    let keep = |track: &&Track| match (mood, filter) {
        (Some(mood), _) => track.artist.moods.contains(&mood),
        (None, Some("popular")) => track.plays > 240,
        (None, Some("discover")) => track.artist.id != seed.artist.id,
        (None, Some("deep")) => track.plays <= 240,
        _ => true,
    };
    pool.into_iter().filter(keep).take(RADIO_PAGE).collect()
}

/// The song a radio starts from, and what the radio is called.
fn seed_of(library: &Library, id: &str) -> Option<(&'static Track, String)> {
    let (track, name): (_, Cow<str>) = if let Some(id) = id.strip_prefix("RDEM") {
        let artist = artist_by_id(id)?;
        (artist.tracks().next()?, artist.name.into())
    } else if let Some(id) = id.strip_prefix("RDAMPL") {
        let list = list_of(library, id)?;
        (list.tracks.last()?, list.title.into())
    } else {
        let track = track_by_id(id.strip_prefix("RDAMVM")?)?;
        (track, track.title.into())
    };
    Some((track, format!("{name} Mix")))
}

fn list_of(library: &Library, id: &str) -> Option<List> {
    if let Some(artist) = id.strip_prefix("RDAO").and_then(artist_by_id) {
        return Some(List { title: artist.name.into(), tracks: artist.tracks().collect() });
    }
    if let Some(playlist) = library.playlist(id) {
        return Some(List { title: playlist.title, tracks: playlist.tracks });
    }
    album_by_playlist_id(id).map(|album| List { title: album.title.into(), tracks: album.tracks().iter().collect() })
}

struct Queue {
    id: String,
    /// Never without tracks.
    list: List,
    radio: bool,
}

fn resolve(library: &Library, target: Target, filter: Option<&str>) -> Option<Queue> {
    if let Some(id) = target.playlist_id
        && let Some(list) = list_of(library, id)
    {
        return (!list.tracks.is_empty()).then(|| Queue { id: id.into(), list, radio: false });
    }
    let wanted = target.video_id.and_then(track_by_id);
    let asked = target.playlist_id.and_then(|id| Some((id.to_owned(), seed_of(library, id)?)));
    let (id, (seed, title)) = asked.or_else(|| {
        let id = radio_id(wanted?);
        let seed = seed_of(library, &id)?;
        Some((id, seed))
    })?;
    let first = wanted.unwrap_or(seed);
    let mut tracks = vec![first];
    tracks.extend(radio_tracks(seed, 0, filter).into_iter().filter(|track| track.video_id != first.video_id));
    Some(Queue { id, list: List { title, tracks }, radio: true })
}

fn shuffle<T>(items: &mut [T], random: fn() -> f64) {
    for i in (1..items.len()).rev() {
        items.swap(i, (random() * (i + 1) as f64) as usize);
    }
}

fn radio_chips(id: &str, selected: Option<&str>) -> Value {
    let filters = [("All", None), ("Popular", Some("popular")), ("Discover", Some("discover")), ("Deep cuts", Some("deep"))];
    let moods = Mood::ALL.map(|mood| (mood.title(), Some(mood.key())));
    chips(filters.into_iter().chain(moods).map(|(title, filter)| {
        let params = encode_token(&json!({}).with("filter", filter.map(Value::from)));
        let endpoint = json!({ "watchEndpoint": { "playlistId": id, "params": params } });
        json!({ "chipCloudChipRenderer": {
            "text": text(title),
            "isSelected": filter == selected,
            "navigationEndpoint": { "queueUpdateCommand": { "fetchContentsCommand": endpoint } },
        } })
    }))
}

fn more(seed: &str, round: u64, filter: Option<&str>) -> Value {
    let token = json!({ "page": "radio", "seed": seed, "round": round }).with("filter", filter.map(Value::from));
    json!([{ "nextRadioContinuationData": { "continuation": encode_token(&token) } }])
}

/// The player page: a queue, and links to the lyrics and related tabs.
pub fn next(library: &Library, target: Target, params: Option<&str>, random: fn() -> f64) -> Option<Value> {
    let shuffled = params == Some(SHUFFLE);
    let filter = token_field(params, "filter");
    let filter = filter.as_deref();
    let Queue { id, list: List { title, mut tracks }, radio } = resolve(library, target, filter)?;
    if shuffled {
        shuffle(&mut tracks, random);
    }
    let index = tracks.iter().position(|track| Some(track.video_id.as_str()) == target.video_id).unwrap_or(0);
    let current = *tracks.get(index)?;

    let mut contents: Vec<_> = tracks.iter().enumerate().map(|(i, track)| queue_item(library, track, &id, i, i == index)).collect();
    if !radio {
        let automix = json!({ "automixPlaylistVideoRenderer": {
            "navigationEndpoint": watch_playlist(&radio_id(tracks.last()?)),
            "automixMode": "AUTOMIX_MODE_DEFAULT_ON",
        } });
        contents.push(json!({ "automixPreviewVideoRenderer": { "content": automix } }));
    }
    let panel =
        json!({ "playlistId": id, "isInfinite": radio, "contents": contents }).with("continuations", radio.then(|| more(&id, 1, filter)));
    let save = json!({ "chipCloudChipRenderer": {
        "text": text("Save"),
        "icon": icon("ADD_TO_PLAYLIST"),
        "navigationEndpoint": { "saveQueueToPlaylistCommand": {} },
    } });
    let queue = json!({ "header": { "musicQueueHeaderRenderer": {
        "title": text("Playing from"), "subtitle": text(&title), "buttons": [save],
    } } })
    .with("subHeaderChipCloud", radio.then(|| radio_chips(&id, filter)))
    .with("content", Some(json!({ "playlistPanelRenderer": panel })));

    let lyrics = lyrics_id(current);
    let lyrics_tab = json!({ "title": "Lyrics" })
        .with("unselectable", lyrics.is_none().then_some(true.into()))
        .with("endpoint", lyrics.map(|id| browse(&id)));
    let tabs = json!([
        { "tabRenderer": { "title": "Up next", "selected": true, "content": { "musicQueueRenderer": queue } } },
        { "tabRenderer": lyrics_tab },
        { "tabRenderer": { "title": "Related", "endpoint": browse(&related_id(current)) } },
    ]);
    Some(json!({
        "contents": { "singleColumnMusicWatchNextResultsRenderer": { "tabbedRenderer": {
            "watchNextTabbedResultsRenderer": { "tabs": tabs },
        } } },
        "currentVideoEndpoint": watch(&current.video_id, Some(&id)),
    }))
}

pub fn radio_continuation(library: &Library, token: &str) -> Option<Value> {
    let token = decode_token(token).filter(|token| token["page"] == "radio")?;
    let id = token["seed"].as_str()?;
    let round = token["round"].as_u64().unwrap_or(1);
    let filter = token["filter"].as_str().filter(|filter| !filter.is_empty());
    let (seed, _) = seed_of(library, id)?;
    let tracks = radio_tracks(seed, round, filter);
    let contents: Vec<_> = tracks.iter().enumerate().map(|(i, track)| queue_item(library, track, id, i, false)).collect();
    Some(json!({ "continuationContents": { "playlistPanelContinuation": {
        "playlistId": id,
        "isInfinite": true,
        "continuations": more(id, round.saturating_add(1), filter),
        "contents": contents,
    } } }))
}

/// Queue rows for “Play next” and “Add to queue”.
pub fn queue(library: &Library, video_ids: &[&str], playlist_id: Option<&str>) -> Option<Value> {
    let tracks = match playlist_id {
        Some(id) => list_of(library, id)?.tracks,
        None => video_ids.iter().filter_map(|id| track_by_id(id)).collect(),
    };
    if tracks.is_empty() {
        return None;
    }
    let row = |(i, track): (usize, &&'static Track)| {
        let id = playlist_id.map_or_else(|| radio_id(track), str::to_owned);
        json!({ "content": queue_item(library, track, &id, i, false) })
    };
    Some(json!({ "queueDatas": tracks.iter().enumerate().map(row).collect::<Vec<_>>() }))
}
