//! One module per page or endpoint.

pub mod actions;
mod collections;
mod explore;
pub mod guide;
mod home;
mod library;
pub mod next;
pub mod player;
pub mod search;
mod watch;

use serde_json::Value;

use crate::library::Library;

/// A page by its id, or the rest of one by the token it ended in.
pub fn browse(library: &Library, id: Option<&str>, params: Option<&str>, continuation: Option<&str>) -> Option<Value> {
    if let Some(token) = continuation {
        return home::continuation(library, token);
    }
    let id = id?;
    match id {
        "FEmusic_home" => return Some(home::home(library, params)),
        "FEmusic_explore" => return Some(explore::explore(library)),
        "FEmusic_new_releases" => return Some(explore::new_releases(library)),
        "FEmusic_charts" => return Some(explore::charts(library)),
        "FEmusic_moods_and_genres" => return Some(explore::mood_index()),
        "FEmusic_moods_and_genres_category" => return explore::mood_category(library, params),
        _ => {}
    }
    if id.starts_with("FEmusic_li") {
        library::library(library, id)
    } else if let Some(video_id) = id.strip_prefix("MPLYt_") {
        watch::lyrics_page(video_id)
    } else if let Some(video_id) = id.strip_prefix("MPTRt_") {
        watch::related_page(library, video_id)
    } else if let Some(playlist_id) = id.strip_prefix("VL") {
        collections::playlist(library, playlist_id)
    } else if id.starts_with("MPREb") {
        collections::album(library, id)
    } else if id.starts_with("UC") {
        collections::artist(library, id)
    } else {
        None
    }
}
