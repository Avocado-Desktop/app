//! One module per page or endpoint.

mod collections;
mod explore;
mod home;
pub mod next;
pub mod player;
pub mod search;
mod watch;

use serde_json::Value;

use crate::taste::Taste;

/// A page by its id, or the rest of one by the token it ended in.
pub fn browse(taste: &Taste, id: Option<&str>, params: Option<&str>, continuation: Option<&str>) -> Option<Value> {
    if let Some(token) = continuation {
        return home::continuation(taste, token);
    }
    let id = id?;
    match id {
        "FEmusic_home" => return Some(home::home(taste, params)),
        "FEmusic_explore" => return Some(explore::explore(taste)),
        "FEmusic_new_releases" => return Some(explore::new_releases(taste)),
        "FEmusic_charts" => return Some(explore::charts(taste)),
        "FEmusic_moods_and_genres" => return Some(explore::mood_index()),
        "FEmusic_moods_and_genres_category" => return explore::mood_category(taste, params),
        _ => {}
    }
    if let Some(video_id) = id.strip_prefix("MPLYt_") {
        watch::lyrics_page(video_id)
    } else if let Some(video_id) = id.strip_prefix("MPTRt_") {
        watch::related_page(taste, video_id)
    } else if let Some(playlist_id) = id.strip_prefix("VL") {
        collections::playlist(taste, playlist_id)
    } else if id.starts_with("MPREb") {
        collections::album(taste, id)
    } else if id.starts_with("UC") {
        collections::artist(taste, id)
    } else {
        None
    }
}
