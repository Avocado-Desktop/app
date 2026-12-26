use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

use crate::library::{Entropy, Library, LikeStatus, PlaylistAction, Target};
use crate::pages::{actions, browse, guide, next, player, search};
use crate::seed::track_by_id;
use crate::song::{BarCache, Song};

/// Every endpoint `respond` knows, so the HTTP layer can register routes.
pub const ENDPOINTS: &[&str] = &[
    "guide",
    "browse",
    "search",
    "next",
    "player",
    "music/get_search_suggestions",
    "music/get_queue",
    "like/like",
    "like/dislike",
    "like/removelike",
    "subscription/subscribe",
    "subscription/unsubscribe",
    "playlist/get_add_to_playlist",
    "playlist/create",
    "playlist/delete",
    "browse/edit_playlist",
    "share/get_share_panel",
];

/// The mock music backend: a fixed catalog, and the library a listener builds from it.
pub struct Catalog {
    library: Mutex<Library>,
    songs: Mutex<HashMap<&'static str, Arc<Song>>>,
    bars: Arc<BarCache>,
    entropy: Entropy,
}

impl Catalog {
    /// `library`: where likes and playlists are kept. `None` keeps them in memory.
    pub fn open(library: Option<PathBuf>) -> Self {
        let now = || SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_millis() as u64);
        Self::with_entropy(library, now, rand::random)
    }

    /// For tests that need the same ids every time: `now` in milliseconds, `random` from 0 to 1 (exclusive).
    #[doc(hidden)]
    pub fn with_entropy(library: Option<PathBuf>, now: fn() -> u64, random: fn() -> f64) -> Self {
        let entropy = Entropy { now, random };
        Self { library: Mutex::new(Library::open(library, entropy)), songs: Mutex::default(), bars: Arc::default(), entropy }
    }

    /// The response to a request, without the envelope every response shares. `None` means not found.
    /// `endpoint` is like "browse" or "music/get_queue"; `origin` is used for share links.
    pub fn respond(&self, endpoint: &str, body: &Map<String, Value>, origin: &str) -> Option<Value> {
        let body = Body(body);
        match endpoint {
            "guide" => Some(guide::guide(&self.library())),
            "browse" => browse(&self.library(), body.text("browseId"), body.text("params"), body.text("continuation")),
            "search" => Some(search::search(&self.library(), body.text("query").unwrap_or_default(), body.text("params"))),
            "next" => match body.text("continuation") {
                Some(token) => next::radio_continuation(&self.library(), token),
                None => next::next(&self.library(), body.target(), body.text("params"), self.entropy.random),
            },
            "player" => {
                let id = body.text("videoId")?;
                Some(player::player(track_by_id(id)?, &*self.song(id)?))
            }
            "music/get_search_suggestions" => Some(search::suggestions(&self.library(), body.text("input").unwrap_or_default())),
            "music/get_queue" => next::queue(&self.library(), &body.texts("videoIds"), body.text("playlistId")),
            "like/like" => self.rate(body, LikeStatus::Like),
            "like/dislike" => self.rate(body, LikeStatus::Dislike),
            "like/removelike" => self.rate(body, LikeStatus::Indifferent),
            "subscription/subscribe" => done(self.library().subscribe(&body.texts("channelIds"), true)),
            "subscription/unsubscribe" => done(self.library().subscribe(&body.texts("channelIds"), false)),
            "playlist/get_add_to_playlist" => Some(actions::add_to_playlist_options(&self.library(), body.target())),
            "playlist/create" => {
                let description = body.text("description").unwrap_or_default();
                let id = self.library().create_playlist(body.text("title")?, description, &body.texts("videoIds"))?;
                Some(json!({ "status": "STATUS_SUCCEEDED", "playlistId": id }))
            }
            "playlist/delete" => done(self.library().delete_playlist(body.text("playlistId")?)),
            "browse/edit_playlist" => done(self.library().edit_playlist(body.text("playlistId")?, &body.playlist_actions())),
            "share/get_share_panel" => actions::share_panel(body.text("serializedSharedEntity")?, origin),
            _ => None,
        }
    }

    /// The audio of a catalog song.
    pub fn song(&self, video_id: &str) -> Option<Arc<Song>> {
        let track = track_by_id(video_id)?;
        let mut songs = self.songs.lock().unwrap_or_else(PoisonError::into_inner);
        let song = songs.entry(&track.video_id).or_insert_with(|| Arc::new(Song::new(track, self.bars.clone())));
        Some(song.clone())
    }

    fn library(&self) -> MutexGuard<'_, Library> {
        self.library.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn rate(&self, body: Body, status: LikeStatus) -> Option<Value> {
        let target = body.0.get("target").and_then(Value::as_object).map(|target| Body(target).target());
        done(self.library().rate(target.unwrap_or_default(), status))
    }
}

fn done(ok: bool) -> Option<Value> {
    ok.then(|| json!({ "status": "STATUS_SUCCEEDED" }))
}

/// A request from outside: every field may be missing or of the wrong type.
#[derive(Clone, Copy)]
struct Body<'a>(&'a Map<String, Value>);

impl<'a> Body<'a> {
    /// Empty text counts as missing.
    fn text(self, field: &str) -> Option<&'a str> {
        self.0.get(field)?.as_str().filter(|text| !text.is_empty())
    }

    fn texts(self, field: &str) -> Vec<&'a str> {
        self.list(field).iter().filter_map(Value::as_str).collect()
    }

    fn list(self, field: &str) -> &'a [Value] {
        self.0.get(field).and_then(Value::as_array).map_or(&[], Vec::as_slice)
    }

    fn target(self) -> Target<'a> {
        Target { video_id: self.text("videoId"), playlist_id: self.text("playlistId") }
    }

    /// Drops malformed edits instead of trusting the client's JSON.
    fn playlist_actions(self) -> Vec<PlaylistAction<'a>> {
        let action = |value: &'a Value| {
            let text = |field: &str| value.get(field)?.as_str();
            Some(match text("action")? {
                "ACTION_ADD_VIDEO" => PlaylistAction::AddVideo(text("addedVideoId")?),
                "ACTION_REMOVE_VIDEO" => PlaylistAction::RemoveVideo(text("removedVideoId")?),
                "ACTION_SET_PLAYLIST_NAME" => PlaylistAction::SetName(text("playlistName")?),
                "ACTION_SET_PLAYLIST_DESCRIPTION" => PlaylistAction::SetDescription(text("playlistDescription")?),
                _ => return None,
            })
        };
        self.list("actions").iter().filter_map(action).collect()
    }
}
