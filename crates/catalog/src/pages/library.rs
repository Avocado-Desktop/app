use serde_json::{Value, json};

use crate::build::atoms::browse;
use crate::build::containers::{chip, chips, message, section_list_with, single_column};
use crate::build::items::{album_card, artist_card, playlist_card, track_row};
use crate::library::{LIKED_ID, Library};
use crate::seed::album_by_playlist_id;

struct Filter {
    title: &'static str,
    /// The id YouTube Music uses for this filter.
    browse_id: &'static str,
    contents: fn(&Library) -> Vec<Value>,
}

const FILTERS: [Filter; 4] = [
    Filter { title: "Playlists", browse_id: "FEmusic_liked_playlists", contents: playlists },
    Filter { title: "Songs", browse_id: "FEmusic_liked_videos", contents: songs },
    Filter { title: "Albums", browse_id: "FEmusic_liked_albums", contents: albums },
    Filter { title: "Artists", browse_id: "FEmusic_library_corpus_track_artists", contents: artists },
];
const LANDING: &str = "FEmusic_library_landing";

fn playlists(library: &Library) -> Vec<Value> {
    library.playlists().iter().map(|playlist| playlist_card(library, playlist)).collect()
}

fn songs(library: &Library) -> Vec<Value> {
    library.liked_songs().tracks.iter().map(|track| track_row(library, track, Some(LIKED_ID), false)).collect()
}

fn albums(library: &Library) -> Vec<Value> {
    library.saved_ids().filter_map(album_by_playlist_id).map(|album| album_card(library, album)).collect()
}

fn artists(library: &Library) -> Vec<Value> {
    library.subscriptions().map(artist_card).collect()
}

/// The library, or the part of it that a filter shows.
pub fn library(library: &Library, browse_id: &str) -> Option<Value> {
    let filter = FILTERS.iter().find(|filter| filter.browse_id == browse_id);
    let (title, items) = match filter {
        Some(filter) => (filter.title, (filter.contents)(library)),
        None if browse_id == LANDING => ("Library", [playlists, albums, artists].iter().flat_map(|of| of(library)).collect()),
        None => return None,
    };
    let header =
        chips(FILTERS.iter().map(|filter| chip(filter.title, filter.browse_id == browse_id, browse(filter.browse_id), browse(LANDING))));
    let body = if items.is_empty() {
        let kind = title.to_lowercase();
        message(&format!("No {kind} yet. What you like, save or subscribe to shows up here."))
    } else if title == "Songs" {
        json!({ "musicShelfRenderer": { "contents": items } })
    } else {
        json!({ "gridRenderer": { "items": items, "itemSize": "COLLECTION_STYLE_ITEM_SIZE_SMALL" } })
    };
    let header = json!({ "musicSideAlignedItemRenderer": { "startItems": [header] } });
    Some(single_column(section_list_with(vec![body], Some(header), None)))
}
