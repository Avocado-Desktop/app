//! What plays, and what plays next. No I/O: the player asks it questions and carries out the answers.
use std::{collections::HashSet, sync::Arc};

use avocado_innertube::{WatchEndpoint, server::Video};
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::protocol::{ItemId, QueueItem, QueueState, Repeat};

/// Songs before the end at which more are asked for.
const NEAR_END: usize = 3;
/// Rows are numbered from 1, so this is never found.
pub const END: ItemId = 0;
/// A station may repeat what it just sent.
const RECENT: usize = 15;

/// The parts of a `next` response that make a queue. Rows stay raw: only the window needs all of them.
#[derive(Debug, Default)]
pub struct Page {
    pub songs: Vec<Value>,
    header: Value,
    chips: Value,
    origin: Origin,
    /// Lyrics, Related and so on, and the song they are about.
    pub tabs: Vec<Value>,
    pub video_id: Option<String>,
}
/// Where a queue comes from, and so how it goes on.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Origin {
    playlist_id: Option<String>,
    is_infinite: bool,
    continuation: Option<String>,
    automix: Option<WatchEndpoint>,
}

fn string(value: &Value, pointer: &str) -> Option<String> {
    value.pointer(pointer)?.as_str().map(Into::into)
}
fn watch(endpoint: &Value) -> Option<WatchEndpoint> {
    let value = endpoint.get("watchPlaylistEndpoint").or_else(|| endpoint.get("watchEndpoint"))?;
    WatchEndpoint::deserialize(value).ok()
}
fn songs_of(contents: Option<&Value>) -> Vec<Value> {
    let nodes = contents.and_then(Value::as_array).into_iter().flatten();
    nodes.filter_map(|node| node.get("playlistPanelVideoRenderer").cloned()).collect()
}
/// Stations and long playlists name their continuation differently.
fn continuation(panel: &Value) -> Option<String> {
    let first = panel.pointer("/continuations/0")?;
    string(first, "/nextRadioContinuationData/continuation").or_else(|| string(first, "/nextContinuationData/continuation"))
}

impl Page {
    pub fn read(response: &Value) -> Self {
        const TABS: &str = "/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs";
        let tabs = response.pointer(TABS).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        let queue = tabs.first().and_then(|tab| tab.pointer("/tabRenderer/content/musicQueueRenderer")).unwrap_or(&Value::Null);
        let panel = queue.pointer("/content/playlistPanelRenderer").unwrap_or(&Value::Null);
        let part = |pointer: &str| queue.pointer(pointer).cloned().unwrap_or_default();
        let automix =
            panel.get("contents").and_then(Value::as_array).into_iter().flatten().find_map(|node| {
                watch(node.pointer("/automixPreviewVideoRenderer/content/automixPlaylistVideoRenderer/navigationEndpoint")?)
            });
        Self {
            songs: songs_of(panel.get("contents")),
            header: part("/header/musicQueueHeaderRenderer"),
            chips: part("/subHeaderChipCloud/chipCloudRenderer"),
            origin: Origin {
                playlist_id: string(panel, "/playlistId"),
                is_infinite: panel.get("isInfinite") == Some(&Value::Bool(true)),
                continuation: continuation(panel),
                automix,
            },
            tabs: tabs.iter().skip(1).cloned().collect(),
            video_id: string(response, "/currentVideoEndpoint/watchEndpoint/videoId"),
        }
    }
    /// Of a request with a continuation.
    pub fn read_more(response: &Value) -> Self {
        let panel = response.pointer("/continuationContents/playlistPanelContinuation").unwrap_or(&Value::Null);
        let origin = Origin { continuation: continuation(panel), ..Origin::default() };
        Self { songs: songs_of(panel.get("contents")), origin, ..Self::default() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub id: ItemId,
    pub video_id: String,
    pub data: Arc<Value>,
}
impl Song {
    pub fn text(&self, field: &str) -> String {
        let text = self.data.get(field).unwrap_or(&Value::Null);
        if let Some(simple) = text.get("simpleText").and_then(Value::as_str) {
            return simple.into();
        }
        let runs = text.get("runs").and_then(Value::as_array).into_iter().flatten();
        runs.filter_map(|run| run.get("text")?.as_str()).collect()
    }
    /// As the row states it.
    pub fn seconds(&self) -> f64 {
        self.text("lengthText").split(':').fold(0., |total, part| total * 60. + part.trim().parse().unwrap_or(0.))
    }
    /// Whether `video` shows more than the cover. Every song on YouTube has one, if only to be there.
    pub fn is_seen_in(&self, video: &Video) -> bool {
        const KIND: &str = "/navigationEndpoint/watchEndpoint/watchEndpointMusicSupportedConfigs/watchEndpointMusicConfig/musicVideoType";
        match self.data.pointer(KIND).and_then(Value::as_str) {
            Some(kind) => kind != "MUSIC_VIDEO_TYPE_ATV",
            // Such as from a library that is kept here. Covers are square
            None => video.width != video.height,
        }
    }
    pub fn cover(&self) -> Option<&str> {
        self.data.pointer("/thumbnail/thumbnails")?.as_array()?.last()?.get("url")?.as_str()
    }
}

/// How to ask for more songs.
#[derive(Debug, Clone, PartialEq)]
pub enum More {
    Continuation(String),
    Automix(WatchEndpoint),
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Queue {
    songs: Vec<Song>,
    index: Option<usize>,
    origin: Origin,
    header: Value,
    chips: Value,
    pub repeat: Repeat,
    /// While shuffled: the order to go back to.
    unshuffled: Option<Vec<ItemId>>,
    last_id: ItemId,
}

impl Queue {
    pub fn current(&self) -> Option<&Song> {
        self.songs.get(self.index?)
    }
    pub fn playlist_id(&self) -> Option<&str> {
        self.origin.playlist_id.as_deref()
    }
    /// For one that was read from a file.
    pub fn is_sound(&self) -> bool {
        let unique: HashSet<_> = self.songs.iter().map(|song| song.id).collect();
        self.current().is_some() && unique.len() == self.songs.len() && unique.iter().all(|id| (1..=self.last_id).contains(id))
    }
    pub fn is_empty(&self) -> bool {
        self.songs.is_empty()
    }
    pub fn state(&self) -> QueueState {
        QueueState {
            items: self.songs.iter().map(|song| QueueItem { id: song.id, data: song.data.clone() }).collect(),
            playlist_id: self.origin.playlist_id.clone(),
            is_infinite: self.origin.is_infinite,
            has_automix: self.origin.automix.is_some(),
            has_more: self.origin.continuation.is_some(),
            header: self.header.clone(),
            chips: self.chips.clone(),
        }
    }

    fn adopt(&mut self, songs: Vec<Value>) -> Vec<Song> {
        let adopt = |data: Value| {
            let video_id = string(&data, "/videoId")?;
            self.last_id += 1;
            Some(Song { id: self.last_id, video_id, data: Arc::new(data) })
        };
        songs.into_iter().filter_map(adopt).collect()
    }
    fn position(&self, id: ItemId) -> Option<usize> {
        self.songs.iter().position(|song| song.id == id)
    }

    /// Starts at the wanted song, or where the server says, or anywhere when shuffling. False when there is nothing to play, which changes nothing.
    pub fn load(&mut self, page: Page, wanted: Option<&str>) -> bool {
        let selected = page.songs.iter().position(|song| song.get("selected") == Some(&Value::Bool(true)));
        let songs = self.adopt(page.songs);
        if songs.is_empty() {
            return false;
        }
        let wanted = wanted.and_then(|id| songs.iter().position(|song| song.video_id == id));
        let anywhere = self.is_shuffled().then(|| rand::random_range(0..songs.len()));
        self.index = Some(wanted.or(anywhere).or(selected).unwrap_or(0).min(songs.len() - 1));
        self.songs = songs;
        if self.is_shuffled() {
            self.shuffle();
        }
        self.origin = page.origin;
        self.header = page.header;
        self.chips = page.chips;
        true
    }
    pub fn retune(&mut self, page: Page) {
        let Some(index) = self.index else { return };
        let current = self.songs[index].video_id.clone();
        let songs = self.adopt(page.songs);
        self.songs.truncate(index + 1);
        let songs = songs.into_iter().filter(|song| song.video_id != current).collect();
        self.append(songs);
        if !page.chips.is_null() {
            self.chips = page.chips;
        }
        self.origin = page.origin;
    }
    /// True when it was empty, so the first of these is now current.
    pub fn insert(&mut self, songs: Vec<Value>, next: bool) -> bool {
        let was_empty = self.current().is_none();
        let after = if next { self.current().map(|song| song.id) } else { Some(END) };
        self.insert_after(songs, after).is_some() && was_empty
    }
    /// None is the start, and an unknown id the end. Returns the first of the new rows.
    pub fn insert_after(&mut self, songs: Vec<Value>, after: Option<ItemId>) -> Option<ItemId> {
        let songs = self.adopt(songs);
        let first = songs.first()?.id;
        if let Some(order) = &mut self.unshuffled {
            let place = |id| order.iter().position(|other| *other == id).map_or(order.len(), |at| at + 1);
            let at = after.map_or(0, place);
            order.splice(at..at, songs.iter().map(|song| song.id));
        }
        let at = after.map_or(0, |id| self.position(id).map_or(self.songs.len(), |at| at + 1));
        self.index = Some(self.index.map_or(0, |index| if at <= index { index + songs.len() } else { index }));
        self.songs.splice(at..at, songs);
        Some(first)
    }
    /// New ones at the end, mixed up among themselves when shuffling.
    fn append(&mut self, mut songs: Vec<Song>) {
        if let Some(order) = &mut self.unshuffled {
            // Some may have been dropped since
            order.retain(|id| self.songs.iter().any(|song| song.id == *id));
            order.extend(songs.iter().map(|song| song.id));
            songs.shuffle(&mut rand::rng());
        }
        self.songs.extend(songs);
    }
    /// True when that was the current song: the one after it takes its place, if there is any.
    pub fn remove(&mut self, id: ItemId) -> bool {
        let (Some(at), Some(index)) = (self.position(id), self.index) else { return false };
        self.songs.remove(at);
        if at < index {
            self.index = Some(index - 1);
        } else if at == index {
            self.index = self.songs.len().checked_sub(1).map(|last| at.min(last));
        }
        at == index
    }
    pub fn move_to(&mut self, id: ItemId, to: usize) {
        let (Some(from), Some(current)) = (self.position(id), self.current().map(|song| song.id)) else { return };
        let song = self.songs.remove(from);
        self.songs.insert(to.min(self.songs.len()), song);
        self.index = self.position(current);
    }
    pub fn is_shuffled(&self) -> bool {
        self.unshuffled.is_some()
    }
    /// On mixes up the queue, and off brings back its order. Stays on for queues loaded later.
    pub fn set_shuffled(&mut self, on: bool) {
        if on == self.is_shuffled() {
            return;
        }
        if on {
            return self.shuffle();
        }
        let order = self.unshuffled.take().unwrap_or_default();
        let current = self.current().map(|song| song.id);
        self.songs.sort_by_key(|song| order.iter().position(|id| *id == song.id).unwrap_or(usize::MAX));
        self.index = current.and_then(|id| self.position(id));
    }
    /// Moves the current song to the top and mixes up the rest.
    fn shuffle(&mut self) {
        self.unshuffled = Some(self.songs.iter().map(|song| song.id).collect());
        let Some(index) = self.index else { return };
        self.songs.swap(0, index);
        self.songs[1..].shuffle(&mut rand::rng());
        self.index = Some(0);
    }
    pub fn cycle_repeat(&mut self) {
        self.repeat = match self.repeat {
            Repeat::None => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::None,
        };
    }

    pub fn jump(&mut self, id: ItemId) -> bool {
        let at = self.position(id);
        self.index = at.or(self.index);
        at.is_some()
    }
    fn is_last(&self) -> bool {
        self.index.is_none_or(|index| index + 1 >= self.songs.len())
    }
    pub fn has_next(&self) -> bool {
        !self.is_last() || (self.repeat == Repeat::All && !self.is_empty())
    }
    pub fn next(&mut self) -> bool {
        let moves = self.has_next();
        if moves {
            self.index = Some(if self.is_last() { 0 } else { self.index.map_or(0, |index| index + 1) });
        }
        moves
    }
    /// What [`next`](Self::next) would lead to by itself. None while the same song repeats.
    pub fn peek_next(&self) -> Option<&Song> {
        if self.repeat == Repeat::One || !self.has_next() {
            return None;
        }
        self.songs.get(if self.is_last() { 0 } else { self.index? + 1 })
    }
    /// Without going round, for skipping songs that won't play.
    pub fn advance(&mut self) -> bool {
        !self.is_last() && self.next()
    }
    pub fn previous(&mut self) -> bool {
        let to = self.index.and_then(|index| index.checked_sub(1));
        self.index = to.or(self.index);
        to.is_some()
    }

    /// `now`: whether or not the end is near.
    pub fn wants_more(&self, autoplay: bool, now: bool) -> Option<More> {
        let near = self.index.is_some_and(|index| index + NEAR_END >= self.songs.len());
        if !(now || near) {
            return None;
        }
        let automix = || self.origin.automix.clone().filter(|_| autoplay).map(More::Automix);
        self.origin.continuation.clone().map(More::Continuation).or_else(automix)
    }
    pub fn extend(&mut self, page: Page) {
        let songs = self.adopt(page.songs);
        let recent: HashSet<_> = self.songs.iter().rev().take(RECENT).map(|song| song.video_id.clone()).collect();
        self.append(songs.into_iter().filter(|song| !recent.contains(&song.video_id)).collect());
        self.origin.continuation = page.origin.continuation;
    }
    /// Asking failed: the queue simply ends.
    pub fn end_here(&mut self) {
        self.origin.continuation = None;
        self.origin.automix = None;
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn song(id: &str) -> Value {
        json!({ "videoId": id, "lengthText": { "runs": [{ "text": "1:02:03" }] } })
    }
    fn page(ids: &str) -> Page {
        Page { songs: ids.chars().map(|c| song(&c.to_string())).collect(), ..Page::default() }
    }
    fn queue(ids: &str, at: &str) -> Queue {
        let mut queue = Queue::default();
        assert!(queue.load(page(ids), Some(at)));
        queue
    }
    fn order(queue: &Queue) -> String {
        queue.songs.iter().map(|song| song.video_id.as_str()).collect()
    }
    #[test]
    fn covers_are_no_videos() {
        let wide = Video { len: 1, width: 1280, height: 720 };
        let square = Video { width: 720, ..wide };
        let of_kind = |kind: Value| {
            let config = json!({ "watchEndpointMusicConfig": { "musicVideoType": kind } });
            let endpoint = json!({ "watchEndpoint": { "watchEndpointMusicSupportedConfigs": config } });
            Song { id: 1, video_id: "a".into(), data: Arc::new(json!({ "navigationEndpoint": endpoint })) }
        };
        let seen = |kind: Value| [wide, square].map(|video| of_kind(kind.clone()).is_seen_in(&video));
        assert_eq!(seen("MUSIC_VIDEO_TYPE_OMV".into()), [true, true]);
        assert_eq!(seen("MUSIC_VIDEO_TYPE_ATV".into()), [false, false]);
        assert_eq!(seen(Value::Null), [true, false]);
    }

    fn current(queue: &Queue) -> &str {
        queue.current().map_or("", |song| &song.video_id)
    }
    fn id(queue: &Queue, video_id: &str) -> ItemId {
        queue.songs.iter().find(|song| song.video_id == video_id).unwrap().id
    }

    #[test]
    fn the_next_song_is_known_ahead() {
        for repeat in [Repeat::None, Repeat::All] {
            for (at, shuffled) in ["a", "b", "c"].into_iter().zip([false, true, false]) {
                let mut queue = queue("abc", at);
                queue.repeat = repeat;
                queue.set_shuffled(shuffled);
                let expected = queue.peek_next().map(|song| song.id);
                let moved = queue.next().then(|| queue.current().unwrap().id);
                assert_eq!(expected, moved, "{at} {repeat:?} {shuffled}");
            }
        }
        let mut queue = queue("abc", "a");
        queue.repeat = Repeat::One;
        assert!(queue.peek_next().is_none());
        assert!(Queue::default().peek_next().is_none());
    }

    #[test]
    fn reads_a_response() {
        let response = json!({
            "currentVideoEndpoint": { "watchEndpoint": { "videoId": "b" } },
            "contents": { "singleColumnMusicWatchNextResultsRenderer": { "tabbedRenderer": { "watchNextTabbedResultsRenderer": { "tabs": [
                { "tabRenderer": { "content": { "musicQueueRenderer": { "content": { "playlistPanelRenderer": {
                    "playlistId": "PL", "contents": [
                        { "playlistPanelVideoRenderer": song("a") }, { "playlistPanelVideoRenderer": { "videoId": "b", "selected": true } },
                        { "automixPreviewVideoRenderer": { "content": { "automixPlaylistVideoRenderer": { "navigationEndpoint": { "watchPlaylistEndpoint": { "playlistId": "RD" } } } } } },
                    ],
                } } } } } },
                { "tabRenderer": { "title": "Lyrics" } },
            ] } } } },
        });
        let page = Page::read(&response);
        assert_eq!((page.songs.len(), page.tabs.len(), page.video_id.as_deref()), (2, 1, Some("b")));
        let mut queue = Queue::default();
        assert!(queue.load(page, None));
        assert_eq!((current(&queue), queue.playlist_id()), ("b", Some("PL")));
        let automix = WatchEndpoint { playlist_id: Some("RD".into()), ..Default::default() };
        assert_eq!(queue.wants_more(true, false), Some(More::Automix(automix)));
        assert_eq!(queue.wants_more(false, false), None);
        assert!(!queue.load(Page::default(), None));
        assert_eq!(current(&queue), "b", "an empty answer changes nothing");
    }

    #[test]
    fn inserts_next_or_last() {
        let mut queue = queue("abc", "a");
        assert!(!queue.insert(vec![song("x")], true));
        assert!(!queue.insert(vec![song("a")], false));
        assert_eq!(order(&queue), "axbca");
        let mut empty = Queue::default();
        assert!(empty.insert(vec![song("x")], true));
        assert_eq!(current(&empty), "x");
    }

    #[test]
    fn removing_keeps_the_current_song_or_moves_on() {
        let mut queue = queue("abcd", "c");
        assert!(!queue.remove(id(&queue, "a")));
        assert_eq!(current(&queue), "c");
        assert!(queue.remove(id(&queue, "c")));
        assert_eq!(current(&queue), "d");
        assert!(queue.remove(id(&queue, "d")));
        assert_eq!(current(&queue), "b");
        assert!(queue.remove(id(&queue, "b")));
        assert!(queue.current().is_none() && !queue.has_next());
    }

    #[test]
    fn moving_follows_the_current_song() {
        let mut queue = queue("abcd", "b");
        queue.move_to(id(&queue, "d"), 0);
        assert_eq!((order(&queue).as_str(), current(&queue)), ("dabc", "b"));
        queue.move_to(id(&queue, "b"), 99);
        assert_eq!((order(&queue).as_str(), current(&queue)), ("dacb", "b"));
    }

    #[test]
    fn steps_and_repeats() {
        let mut queue = queue("ab", "b");
        assert!(!queue.next());
        queue.cycle_repeat();
        assert!(!queue.advance(), "skipping broken songs must not go round");
        assert!(queue.next());
        assert_eq!(current(&queue), "a");
        assert!(!queue.previous());
    }

    #[test]
    fn inserts_anywhere() {
        let mut queue = queue("abc", "b");
        assert_eq!(queue.insert_after(vec![], None), None);
        let first = queue.insert_after(vec![song("x"), song("y")], None);
        assert_eq!((order(&queue).as_str(), current(&queue)), ("xyabc", "b"));
        assert_eq!(first, Some(id(&queue, "x")));
        queue.insert_after(vec![song("z")], Some(id(&queue, "b")));
        queue.insert_after(vec![song("w")], Some(9999));
        assert_eq!((order(&queue).as_str(), current(&queue)), ("xyabzcw", "b"));
    }

    #[test]
    fn shuffling_can_be_undone() {
        const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";
        let mut queue = queue(LETTERS, "m");
        queue.set_shuffled(true);
        assert!(order(&queue).starts_with('m') && order(&queue) != LETTERS && order(&queue).len() == 26);
        // What happens meanwhile is kept
        queue.insert(vec![song("1")], true);
        queue.insert(vec![song("2")], false);
        queue.remove(id(&queue, "c"));
        assert!(order(&queue).starts_with("m1") && order(&queue).ends_with('2'));
        queue.extend(page("34"));
        queue.set_shuffled(false);
        assert_eq!((order(&queue).as_str(), current(&queue)), ("abdefghijklm1nopqrstuvwxyz234", "m"));

        // It stays on for the next queue, which then begins anywhere unless a song was chosen
        queue.set_shuffled(true);
        assert!(queue.load(page(LETTERS), Some("q")) && order(&queue).starts_with('q'));
        assert!(queue.load(page(LETTERS), None) && order(&queue) != LETTERS);
        queue.set_shuffled(false);
        assert_eq!(order(&queue), LETTERS);
        let mut empty = Queue::default();
        empty.set_shuffled(true);
        assert!(empty.is_shuffled() && empty.current().is_none());
    }

    #[test]
    fn retuning_and_extending_avoid_repeats() {
        let mut queue = queue("abc", "b");
        queue.retune(page("xby"));
        assert_eq!(order(&queue), "abxy");
        queue.extend(page("yz"));
        assert_eq!(order(&queue), "abxyz");
        assert_eq!(queue.wants_more(true, true), None);
    }

    #[test]
    fn reads_lengths() {
        assert_eq!(queue("a", "a").current().unwrap().seconds(), 3723.);
    }
}
