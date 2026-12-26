//! What whoever is signed in to the service did. Everything else in it is fixed.

use avocado_library::strings::{base36, trim};
use avocado_library::{LIKED_ID, LikeStatus, Marks, Playlist, PlaylistAction, PlaylistKind, Target, drawn};

use crate::seed::{Artist, Track, album_by_playlist_id, artist_by_id, playlist_by_id, track_by_id};

/// Where chance comes from, so that tests can take it away.
#[derive(Clone, Copy)]
pub struct Entropy {
    /// Milliseconds since 1970.
    pub now: fn() -> u64,
    /// From 0 to 1 (exclusive).
    pub random: fn() -> f64,
}

/// Lists are most recent first.
#[derive(Default)]
struct State {
    liked: Vec<String>,
    disliked: Vec<String>,
    /// Playlist ids, albums included through their audio playlist id.
    saved: Vec<String>,
    subscribed: Vec<String>,
    playlists: Vec<OwnPlaylist>,
}

struct OwnPlaylist {
    id: String,
    title: String,
    description: String,
    video_ids: Vec<String>,
}

/// A playlist and its songs.
pub type Filled = (Playlist, Vec<&'static Track>);

impl OwnPlaylist {
    fn filled(&self) -> Filled {
        let tracks = tracks_of(&self.video_ids);
        let playlist = Playlist {
            id: self.id.clone(),
            kind: PlaylistKind::Own,
            title: self.title.clone(),
            description: self.description.clone(),
            owner: "You".into(),
            count: Some(tracks.len()),
            cover: drawn(&self.id),
            shared: true,
        };
        (playlist, tracks)
    }
}

pub struct Taste {
    state: State,
    entropy: Entropy,
    /// Follows the state.
    pub marks: Marks,
}

impl Taste {
    pub fn new(entropy: Entropy) -> Self {
        Self { state: State::default(), entropy, marks: Marks::default() }
    }

    fn mark(&mut self) {
        let State { liked, disliked, saved, subscribed, playlists } = &self.state;
        let rated = |ids: &[String], liked: bool| ids.iter().map(|id| (id.clone(), liked)).collect::<Vec<_>>();
        self.marks = Marks {
            ratings: rated(liked, true).into_iter().chain(rated(disliked, false)).collect(),
            saved: saved.iter().cloned().collect(),
            subscribed: subscribed.iter().cloned().collect(),
            own: playlists.iter().map(|playlist| playlist.id.clone()).collect(),
        };
    }

    fn is_own(&self, playlist_id: &str) -> bool {
        self.state.playlists.iter().any(|playlist| playlist.id == playlist_id)
    }

    /// Returns false when the target doesn't exist. Liking a playlist or album is how it gets saved.
    pub fn rate(&mut self, target: Target, status: LikeStatus) -> bool {
        let State { liked, disliked, saved, .. } = &mut self.state;
        match target {
            Target { video_id: Some(id), .. } if track_by_id(id).is_some() => {
                remove(liked, id);
                remove(disliked, id);
                match status {
                    LikeStatus::Like => liked.insert(0, id.into()),
                    LikeStatus::Dislike => disliked.insert(0, id.into()),
                    LikeStatus::Indifferent => {}
                }
            }
            Target { video_id: None, playlist_id: Some(id) } if playlist_by_id(id).is_some() || album_by_playlist_id(id).is_some() => {
                remove(saved, id);
                if status == LikeStatus::Like {
                    saved.insert(0, id.into());
                }
            }
            _ => return false,
        }
        self.mark();
        true
    }

    pub fn subscribe(&mut self, ids: &[&str], on: bool) -> bool {
        if ids.is_empty() || !ids.iter().all(|id| artist_by_id(id).is_some()) {
            return false;
        }
        let subscribed = &mut self.state.subscribed;
        subscribed.retain(|id| !ids.contains(&id.as_str()));
        if on {
            subscribed.splice(..0, ids.iter().map(|&id| id.into()));
        }
        self.mark();
        true
    }

    /// The new playlist's id, or `None` without a title.
    pub fn create_playlist(&mut self, title: &str, description: &str, video_ids: &[&str]) -> Option<String> {
        let title = trim(title);
        if title.is_empty() {
            return None;
        }
        let id = self.new_id();
        let playlist = OwnPlaylist {
            id: id.clone(),
            title: title.into(),
            description: trim(description).into(),
            video_ids: tracks_of(video_ids).iter().map(|track| track.video_id.clone()).collect(),
        };
        self.state.playlists.insert(0, playlist);
        self.mark();
        Some(id)
    }

    fn new_id(&self) -> String {
        let now = base36((self.entropy.now)());
        let mut number = ((self.entropy.random)() * 1e6) as u64;
        loop {
            let id = format!("PLown{now}{}", base36(number));
            if !self.is_own(&id) {
                return id;
            }
            number += 1;
        }
    }

    pub fn delete_playlist(&mut self, id: &str) -> bool {
        if !self.is_own(id) {
            return false;
        }
        self.state.playlists.retain(|playlist| playlist.id != id);
        self.mark();
        true
    }

    pub fn edit_playlist(&mut self, id: &str, actions: &[PlaylistAction]) -> bool {
        let Some(playlist) = self.state.playlists.iter_mut().find(|playlist| playlist.id == id) else { return false };
        for action in actions {
            match *action {
                PlaylistAction::AddVideo(id) => {
                    if track_by_id(id).is_some() && !contains(&playlist.video_ids, id) {
                        playlist.video_ids.push(id.into());
                    }
                }
                PlaylistAction::RemoveVideo(id) => remove(&mut playlist.video_ids, id),
                PlaylistAction::SetName(name) => {
                    if !trim(name).is_empty() {
                        playlist.title = trim(name).into();
                    }
                }
                PlaylistAction::SetDescription(description) => playlist.description = trim(description).into(),
            }
        }
        true
    }

    pub fn own_playlists(&self) -> Vec<Filled> {
        self.state.playlists.iter().map(OwnPlaylist::filled).collect()
    }

    pub fn liked_songs(&self) -> Filled {
        let tracks = tracks_of(&self.state.liked);
        let playlist = Playlist {
            id: LIKED_ID.into(),
            kind: PlaylistKind::Liked,
            title: "Liked Music".into(),
            description: "Songs you like end up here.".into(),
            owner: "Auto playlist".into(),
            count: Some(tracks.len()),
            cover: drawn(LIKED_ID),
            shared: true,
        };
        (playlist, tracks)
    }

    /// The listener's collection: liked songs, own playlists, then saved ones.
    pub fn playlists(&self) -> Vec<Playlist> {
        let own = [self.liked_songs()].into_iter().chain(self.own_playlists()).map(|(playlist, _)| playlist);
        own.chain(self.saved_ids().filter_map(playlist_by_id).map(|playlist| (**playlist).clone())).collect()
    }

    /// Any playlist by id: the service's, the listener's, or liked songs.
    pub fn playlist(&self, id: &str) -> Option<Filled> {
        if id == LIKED_ID {
            return Some(self.liked_songs());
        }
        let own = self.state.playlists.iter().find(|playlist| playlist.id == id);
        own.map(OwnPlaylist::filled).or_else(|| playlist_by_id(id).map(|playlist| ((**playlist).clone(), playlist.tracks.clone())))
    }

    pub fn saved_ids(&self) -> impl Iterator<Item = &str> {
        self.state.saved.iter().map(String::as_str)
    }

    pub fn subscriptions(&self) -> impl Iterator<Item = &'static Artist> {
        self.state.subscribed.iter().filter_map(|id| artist_by_id(id))
    }
}

fn contains(list: &[String], id: &str) -> bool {
    list.iter().any(|x| x == id)
}

fn remove(list: &mut Vec<String>, id: &str) {
    list.retain(|x| x != id);
}

fn tracks_of(ids: &[impl AsRef<str>]) -> Vec<&'static Track> {
    ids.iter().filter_map(|id| track_by_id(id.as_ref())).collect()
}
