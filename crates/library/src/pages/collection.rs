use serde_json::{Value, json};

use crate::build::atoms::browse;
use crate::build::containers::{chip, chips, message, section_list_with, single_column};
use crate::build::items::{album_card, artist_card, playlist_card, track_row};
use crate::{Album, Artist, LIKED_ID, Marks, Playlist, Song};

/// Everything in a library, most recent first.
#[derive(Debug, Default)]
pub struct Collection {
    /// Liked songs, the listener's own, then saved ones.
    pub playlists: Vec<Playlist>,
    /// The liked ones.
    pub songs: Vec<Song>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
}

struct Filter {
    title: &'static str,
    /// The id YouTube Music uses for this filter.
    browse_id: &'static str,
    contents: fn(&Marks, &Collection) -> Vec<Value>,
}

const FILTERS: [Filter; 4] = [
    Filter { title: "Playlists", browse_id: "FEmusic_liked_playlists", contents: playlists },
    Filter { title: "Songs", browse_id: "FEmusic_liked_videos", contents: songs },
    Filter { title: "Albums", browse_id: "FEmusic_liked_albums", contents: albums },
    Filter { title: "Artists", browse_id: "FEmusic_library_corpus_track_artists", contents: artists },
];
const LANDING: &str = "FEmusic_library_landing";

fn playlists(marks: &Marks, collection: &Collection) -> Vec<Value> {
    collection.playlists.iter().map(|playlist| playlist_card(marks, playlist)).collect()
}

fn songs(marks: &Marks, collection: &Collection) -> Vec<Value> {
    collection.songs.iter().map(|song| track_row(marks, song, Some(LIKED_ID), false)).collect()
}

fn albums(marks: &Marks, collection: &Collection) -> Vec<Value> {
    collection.albums.iter().map(|album| album_card(marks, album)).collect()
}

fn artists(_: &Marks, collection: &Collection) -> Vec<Value> {
    collection.artists.iter().map(artist_card).collect()
}

/// The library, or the part of it that a filter shows. `None` for an id that isn't one of its pages.
pub fn collection(marks: &Marks, collection: &Collection, browse_id: &str) -> Option<Value> {
    let filter = FILTERS.iter().find(|filter| filter.browse_id == browse_id);
    let (title, items) = match filter {
        Some(filter) => (filter.title, (filter.contents)(marks, collection)),
        None if browse_id == LANDING => {
            ("Library", [playlists, albums, artists].iter().flat_map(|part| part(marks, collection)).collect::<Vec<_>>())
        }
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
