use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use avocado_innertube::server::{Answer, File, Reply, Server, Video};
use avocado_library::pages::{Collection, add_to_playlist_options, collection, guide, share_panel};
use avocado_library::{LikeStatus, Request};
use bytes::Bytes;
use serde_json::{Map, Value, json};

use crate::VIDEO;
use crate::pages::{browse, next, player, search};
use crate::seed::{Track, album_by_playlist_id, track_by_id};
use crate::song::{BarCache, Song};
use crate::taste::{Entropy, Taste};

/// Every endpoint `respond` knows.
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

/// The songs with a video: Kettle and Condensation. That of the second can't be had.
const SEEN: &str = "11rw0k3i5h9";
const SEEN_IN_VAIN: &str = "celmu9a2zqz";

/// An invented music service, and what its only account did there. All in memory.
pub struct Catalog {
    taste: Mutex<Taste>,
    songs: Mutex<HashMap<&'static str, Arc<Song>>>,
    bars: Arc<BarCache>,
    entropy: Entropy,
}

impl Default for Catalog {
    fn default() -> Self {
        Self::new()
    }
}

impl Catalog {
    pub fn new() -> Self {
        let now = || SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_millis() as u64);
        Self::with_entropy(now, rand::random)
    }

    /// For tests that need the same ids every time: `now` in milliseconds, `random` from 0 to 1 (exclusive).
    pub fn with_entropy(now: fn() -> u64, random: fn() -> f64) -> Self {
        let entropy = Entropy { now, random };
        Self { taste: Mutex::new(Taste::new(entropy)), songs: Mutex::default(), bars: Arc::default(), entropy }
    }

    /// The response to a request, without the envelope every response shares. `None` means not found.
    /// `endpoint` is like "browse" or "music/get_queue"; `origin` is used for share links.
    pub fn respond(&self, endpoint: &str, body: &Map<String, Value>, origin: &str) -> Option<Value> {
        let request = Request(body);
        match endpoint {
            "guide" => Some(guide(&self.taste().playlists())),
            "browse" => {
                let taste = self.taste();
                let id = request.text("browseId").filter(|id| id.starts_with("FEmusic_li") && !body.contains_key("continuation"));
                match id {
                    Some(id) => collection(&taste.marks, &collected(&taste), id),
                    None => browse(&taste, request.text("browseId"), request.text("params"), request.text("continuation")),
                }
            }
            "search" => Some(search::search(&self.taste(), request.text("query").unwrap_or_default(), request.text("params"))),
            "next" => match request.text("continuation") {
                Some(token) => next::radio_continuation(&self.taste(), token),
                None => next::next(&self.taste(), request.itself(), request.text("params"), self.entropy.random),
            },
            "player" => {
                let id = request.text("videoId")?;
                Some(player::player(track_by_id(id)?, &*self.song(id)?))
            }
            "music/get_search_suggestions" => Some(search::suggestions(&self.taste(), request.text("input").unwrap_or_default())),
            "music/get_queue" => next::queue(&self.taste(), &request.texts("videoIds"), request.text("playlistId")),
            "like/like" => done(self.taste().rate(request.target(), LikeStatus::Like)),
            "like/dislike" => done(self.taste().rate(request.target(), LikeStatus::Dislike)),
            "like/removelike" => done(self.taste().rate(request.target(), LikeStatus::Indifferent)),
            "subscription/subscribe" => done(self.taste().subscribe(&request.texts("channelIds"), true)),
            "subscription/unsubscribe" => done(self.taste().subscribe(&request.texts("channelIds"), false)),
            "playlist/get_add_to_playlist" => options(&self.taste(), request),
            "playlist/create" => {
                let description = request.text("description").unwrap_or_default();
                let id = self.taste().create_playlist(request.text("title")?, description, &request.texts("videoIds"))?;
                Some(json!({ "status": "STATUS_SUCCEEDED", "playlistId": id }))
            }
            "playlist/delete" => done(self.taste().delete_playlist(request.text("playlistId")?)),
            "browse/edit_playlist" => done(self.taste().edit_playlist(request.text("playlistId")?, &request.playlist_actions())),
            "share/get_share_panel" => share_panel(request.text("serializedSharedEntity")?, origin),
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

    fn taste(&self) -> MutexGuard<'_, Taste> {
        self.taste.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn done(ok: bool) -> Option<Value> {
    ok.then(|| json!({ "status": "STATUS_SUCCEEDED" }))
}

fn collected(taste: &Taste) -> Collection {
    Collection {
        playlists: taste.playlists(),
        songs: taste.liked_songs().1.into_iter().map(|track| (**track).clone()).collect(),
        albums: taste.saved_ids().filter_map(album_by_playlist_id).map(|album| (**album).clone()).collect(),
        artists: taste.subscriptions().map(|artist| (**artist).clone()).collect(),
    }
}

/// Without songs it is no question, for YouTube neither.
fn options(taste: &Taste, request: Request) -> Option<Value> {
    let wanted: Vec<String> = match request.text("playlistId") {
        Some(id) => {
            let id_of = |track: &Track| track.video_id.clone();
            let album = || album_by_playlist_id(id).map(|album| album.tracks().iter().map(id_of).collect());
            let list = taste.playlist(id).map(|(_, tracks)| tracks.into_iter().map(id_of).collect());
            list.or_else(album).unwrap_or_default()
        }
        None => request.texts("videoIds").into_iter().map(Into::into).collect(),
    };
    let options = taste.own_playlists().into_iter().map(|(playlist, tracks)| {
        let has = |id: &String| tracks.iter().any(|track| track.video_id == *id);
        (playlist, wanted.iter().all(has))
    });
    (!wanted.is_empty()).then(|| add_to_playlist_options(&options.collect::<Vec<_>>()))
}

struct Film;
impl File for Film {
    fn len(&self) -> u64 {
        VIDEO.len() as u64
    }
    fn mime_type(&self) -> &str {
        "video/mp4"
    }
    fn read(&self, at: u64, count: usize) -> std::io::Result<Bytes> {
        let start = VIDEO.len().min(at as usize);
        Ok(Bytes::from_static(&VIDEO[start..VIDEO.len().min(start.saturating_add(count))]))
    }
}

impl Server for Catalog {
    fn id(&self) -> &str {
        "catalog"
    }
    fn origin(&self) -> &str {
        "https://avocado.test"
    }
    fn post<'a>(&'a self, endpoint: &'a str, body: Map<String, Value>) -> Answer<'a, Reply> {
        Box::pin(async move {
            // Quick, except for the first `player` of a song, which composes it
            let Some(Value::Object(response)) = tokio::task::block_in_place(|| self.respond(endpoint, &body, self.origin())) else {
                return Reply::not_found();
            };
            let mut json = json!({ "responseContext": { "serviceTrackingParams": [] }, "trackingParams": "" });
            if let Some(envelope) = json.as_object_mut() {
                envelope.extend(response);
            }
            Reply::ok(json)
        })
    }
    fn video<'a>(&'a self, video_id: &'a str) -> Answer<'a, Option<Video>> {
        Box::pin(
            async move { [SEEN, SEEN_IN_VAIN].contains(&video_id).then_some(Video { len: VIDEO.len() as u64, width: 320, height: 180 }) },
        )
    }
    fn film<'a>(&'a self, video_id: &'a str) -> Answer<'a, Option<Arc<dyn File>>> {
        Box::pin(async move { (video_id == SEEN).then(|| Arc::new(Film) as Arc<dyn File>) })
    }
    fn file<'a>(&'a self, video_id: &'a str) -> Answer<'a, Option<Arc<dyn File>>> {
        Box::pin(async move { Some(self.song(video_id)? as Arc<dyn File>) })
    }
}
