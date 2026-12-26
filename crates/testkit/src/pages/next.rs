use std::borrow::Cow;
use std::cmp::Reverse;

use serde_json::{Value, json};

use super::watch::{lyrics_id, related_id};
use crate::seed::{Mood, TRACKS, Track, album_by_playlist_id, artist_by_id, track_by_id};
use crate::taste::Taste;
use avocado_library::build::With;
use avocado_library::build::atoms::{SHUFFLE, text};
use avocado_library::build::containers::chips;
use avocado_library::build::items::{queue_item, radio_id};
use avocado_library::pages::{self, Tabs};
use avocado_library::strings::hash;
use avocado_library::{Target, decode_token, encode_token, token_field};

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
fn seed_of(taste: &Taste, id: &str) -> Option<(&'static Track, String)> {
    let (track, name): (_, Cow<str>) = if let Some(id) = id.strip_prefix("RDEM") {
        let artist = artist_by_id(id)?;
        (artist.tracks().next()?, artist.name.as_str().into())
    } else if let Some(id) = id.strip_prefix("RDAMPL") {
        let list = list_of(taste, id)?;
        (list.tracks.last()?, list.title.into())
    } else {
        let track = track_by_id(id.strip_prefix("RDAMVM")?)?;
        (track, track.title.as_str().into())
    };
    Some((track, format!("{name} Mix")))
}

fn list_of(taste: &Taste, id: &str) -> Option<List> {
    if let Some(artist) = id.strip_prefix("RDAO").and_then(artist_by_id) {
        return Some(List { title: artist.name.clone(), tracks: artist.tracks().collect() });
    }
    if let Some((playlist, tracks)) = taste.playlist(id) {
        return Some(List { title: playlist.title, tracks });
    }
    album_by_playlist_id(id).map(|album| List { title: album.title.clone(), tracks: album.tracks().iter().collect() })
}

struct Queue {
    id: String,
    /// Never without tracks.
    list: List,
    radio: bool,
}

fn resolve(taste: &Taste, target: Target, filter: Option<&str>) -> Option<Queue> {
    if let Some(id) = target.playlist_id
        && let Some(list) = list_of(taste, id)
    {
        return (!list.tracks.is_empty()).then(|| Queue { id: id.into(), list, radio: false });
    }
    let wanted = target.video_id.and_then(track_by_id);
    let asked = target.playlist_id.and_then(|id| Some((id.to_owned(), seed_of(taste, id)?)));
    let (id, (seed, title)) = asked.or_else(|| {
        let id = radio_id(&wanted?.video_id);
        let seed = seed_of(taste, &id)?;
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
pub fn next(taste: &Taste, target: Target, params: Option<&str>, random: fn() -> f64) -> Option<Value> {
    let shuffled = params == Some(SHUFFLE);
    let filter = token_field(params, "filter");
    let filter = filter.as_deref();
    let Queue { id, list: List { title, mut tracks }, radio } = resolve(taste, target, filter)?;
    if shuffled {
        shuffle(&mut tracks, random);
    }
    let index = tracks.iter().position(|track| Some(track.video_id.as_str()) == target.video_id).unwrap_or(0);
    let current = *tracks.get(index)?;

    let mut contents: Vec<_> = tracks.iter().enumerate().map(|(i, track)| queue_item(&taste.marks, track, &id, i, i == index)).collect();
    if !radio {
        contents.push(pages::automix(tracks.last()?));
    }
    let panel =
        json!({ "playlistId": id, "isInfinite": radio, "contents": contents }).with("continuations", radio.then(|| more(&id, 1, filter)));
    let mut tabs = vec![pages::queue_tab(&title, panel, radio.then(|| radio_chips(&id, filter)))];
    tabs.extend(Tabs { lyrics: lyrics_id(current), related: Some(related_id(current)) }.build());
    Some(pages::page(tabs, &current.video_id, &id))
}

pub fn radio_continuation(taste: &Taste, token: &str) -> Option<Value> {
    let token = decode_token(token).filter(|token| token["page"] == "radio")?;
    let id = token["seed"].as_str()?;
    let round = token["round"].as_u64().unwrap_or(1);
    let filter = token["filter"].as_str().filter(|filter| !filter.is_empty());
    let (seed, _) = seed_of(taste, id)?;
    let tracks = radio_tracks(seed, round, filter);
    let contents: Vec<_> = tracks.iter().enumerate().map(|(i, track)| queue_item(&taste.marks, track, id, i, false)).collect();
    Some(json!({ "continuationContents": { "playlistPanelContinuation": {
        "playlistId": id,
        "isInfinite": true,
        "continuations": more(id, round.saturating_add(1), filter),
        "contents": contents,
    } } }))
}

/// Queue rows for “Play next” and “Add to queue”.
pub fn queue(taste: &Taste, video_ids: &[&str], playlist_id: Option<&str>) -> Option<Value> {
    let tracks = match playlist_id {
        Some(id) => list_of(taste, id)?.tracks,
        None => video_ids.iter().filter_map(|id| track_by_id(id)).collect(),
    };
    if tracks.is_empty() {
        return None;
    }
    let songs: Vec<_> = tracks.into_iter().map(|track| (**track).clone()).collect();
    Some(pages::queue_datas(&taste.marks, &songs, playlist_id))
}
