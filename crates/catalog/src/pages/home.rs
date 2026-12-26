use serde_json::{Value, json};

use crate::build::With;
use crate::build::atoms::{browse, browse_with, thumb};
use crate::build::containers::{Carousel, carousel, chip, chips, continuations, mood_button, section_list_with, single_column};
use crate::build::items::{album_card, artist_card, playlist_card, radio_id, track_row};
use crate::library::Library;
use crate::seed::{ALBUMS, ARTISTS, Mood, PLAYLISTS, TRACKS, hash};
use crate::token::{decode_token, encode_token, token_field};

const PAGE_SIZE: usize = 3;

/// The home page, top to bottom. Reorder, add or remove shelves here; the frontend needs no change.
fn shelves(library: &Library, mood: Option<Mood>) -> Vec<Value> {
    let fits = |moods: &[Mood]| mood.is_none_or(|mood| moods.contains(&mood));
    let artists: Vec<_> = ARTISTS.iter().filter(|artist| fits(artist.moods)).collect();
    let albums: Vec<_> = ALBUMS.iter().filter(|album| fits(album.artist.moods)).collect();
    let mut quick: Vec<_> = TRACKS.iter().filter(|track| fits(track.artist.moods)).collect();
    quick.sort_by_key(|track| hash(&track.video_id));
    let playlists = PLAYLISTS.iter().filter(|playlist| fits(playlist.moods));
    let playlists_title = mood.map_or("Made for right now".into(), |mood| format!("{} playlists", mood.title()));

    let mut shelves = vec![
        Carousel {
            title: "Quick picks",
            contents: quick.iter().take(16).map(|track| track_row(library, track, Some(&radio_id(track)), true)).collect(),
            strapline: Some("Start a radio from a song"),
            per_column: Some(4),
            ..Default::default()
        }
        .build(),
        carousel(&playlists_title, playlists.map(|playlist| playlist_card(library, playlist))),
        Carousel {
            title: "New releases",
            contents: albums.iter().filter(|album| album.year >= 2024).map(|album| album_card(library, album)).collect(),
            more: Some(browse("FEmusic_new_releases")),
            ..Default::default()
        }
        .build(),
        carousel("Artists you might like", artists.iter().map(|artist| artist_card(artist))),
        Carousel {
            title: "From the back catalogue",
            contents: albums.iter().filter(|album| album.year < 2024).map(|album| album_card(library, album)).collect(),
            strapline: Some("Still good"),
            ..Default::default()
        }
        .build(),
    ];
    if mood.is_none() {
        let moods = Carousel {
            title: "Moods",
            contents: Mood::ALL.map(mood_button).into(),
            more: Some(browse("FEmusic_moods_and_genres")),
            per_column: Some(2),
            ..Default::default()
        };
        shelves.push(moods.build());
    }
    shelves.extend(artists.iter().take(2).map(|artist| {
        Carousel {
            title: artist.name,
            contents: artist.albums().map(|album| album_card(library, album)).collect(),
            strapline: Some("More from"),
            more: Some(browse(&artist.id)),
            ..Default::default()
        }
        .build()
    }));
    shelves
}

/// The shelves from `offset`, and the token for the ones after them.
fn page(library: &Library, offset: usize, mood: Option<Mood>) -> (Vec<Value>, Option<Value>) {
    let all = shelves(library, mood);
    let end = offset.saturating_add(PAGE_SIZE);
    let next = (end < all.len()).then(|| json!({ "page": "home", "offset": end }).with("mood", mood.map(|mood| mood.key().into())));
    (all.into_iter().skip(offset).take(PAGE_SIZE).collect(), next)
}

pub fn home(library: &Library, params: Option<&str>) -> Value {
    let mood = token_field(params, "mood").and_then(|key| Mood::from_key(&key));
    let header = chips(Mood::ALL.map(|option| {
        let select = browse_with("FEmusic_home", Some(encode_token(&json!({ "mood": option.key() }))));
        chip(option.title(), mood == Some(option), select, browse("FEmusic_home"))
    }));
    let (contents, next) = page(library, 0, mood);
    let background = format!("home-{}", mood.map_or("all", Mood::key));
    single_column(section_list_with(contents, Some(header), next)).with("background", Some(thumb(&background)))
}

pub fn continuation(library: &Library, token: &str) -> Option<Value> {
    let token = decode_token(token).filter(|token| token["page"] == "home")?;
    let offset = token["offset"].as_u64().and_then(|offset| offset.try_into().ok()).unwrap_or(0);
    let mood = token["mood"].as_str().and_then(Mood::from_key);
    let (contents, next) = page(library, offset, mood);
    let list = json!({ "contents": contents }).with("continuations", next.map(|token| continuations(&token)));
    Some(json!({ "continuationContents": { "sectionListContinuation": list } }))
}
