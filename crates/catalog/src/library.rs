//! What the listener did. Everything else in the catalog is fixed.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::seed::{Artist, Playlist, Track, album_by_playlist_id, artist_by_id, playlist_by_id, track_by_id};
use crate::strings::{base36, trim};

/// YouTube Music's own id for the liked songs playlist.
pub const LIKED_ID: &str = "LM";

/// Where chance comes from, so that tests can take it away.
#[derive(Clone, Copy)]
pub struct Entropy {
    /// Milliseconds since 1970.
    pub now: fn() -> u64,
    /// From 0 to 1 (exclusive).
    pub random: fn() -> f64,
}

/// The file's contents. Lists are most recent first.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    liked: Vec<String>,
    disliked: Vec<String>,
    /// Playlist ids, albums included through their audio playlist id.
    saved: Vec<String>,
    subscribed: Vec<String>,
    playlists: Vec<OwnPlaylist>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OwnPlaylist {
    id: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    video_ids: Vec<String>,
}

impl OwnPlaylist {
    fn to_playlist(&self) -> Playlist {
        Playlist {
            id: self.id.clone(),
            title: self.title.clone(),
            description: self.description.clone(),
            moods: &[],
            tracks: tracks_of(&self.video_ids),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LikeStatus {
    Like,
    Dislike,
    Indifferent,
}

impl LikeStatus {
    pub const ALL: [Self; 3] = [Self::Like, Self::Dislike, Self::Indifferent];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Like => "LIKE",
            Self::Dislike => "DISLIKE",
            Self::Indifferent => "INDIFFERENT",
        }
    }
}

/// What a like is about: a song, or else a playlist or album.
#[derive(Clone, Copy, Default)]
pub struct Target<'a> {
    pub video_id: Option<&'a str>,
    pub playlist_id: Option<&'a str>,
}

pub enum PlaylistAction<'a> {
    AddVideo(&'a str),
    RemoveVideo(&'a str),
    SetName(&'a str),
    SetDescription(&'a str),
}

pub struct Library {
    /// `None` keeps the library in memory.
    file: Option<PathBuf>,
    state: State,
    entropy: Entropy,
}

impl Library {
    pub fn open(file: Option<PathBuf>, entropy: Entropy) -> Self {
        let mut library = Self { file, state: State::default(), entropy };
        let Some(file) = &library.file else { return library };
        match load(file) {
            Ok(state) => library.state = state,
            Err(error) => {
                // Keep the unreadable file for a human instead of overwriting it on the next save
                let broken = with_suffix(file, ".broken");
                match fs::rename(file, &broken) {
                    Ok(()) => {
                        tracing::error!(%error, "Library file was unreadable and has been set aside: {}", broken.display());
                    }
                    Err(rename) => {
                        tracing::error!(%error, %rename, "Library file is unreadable, changes won't be saved: {}", file.display());
                        library.file = None;
                    }
                }
            }
        }
        library
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        if let Err(error) = store(file, &self.state) {
            tracing::error!(%error, "Library could not be saved: {}", file.display());
        }
    }

    pub fn like_status(&self, video_id: &str) -> LikeStatus {
        if contains(&self.state.liked, video_id) {
            LikeStatus::Like
        } else if contains(&self.state.disliked, video_id) {
            LikeStatus::Dislike
        } else {
            LikeStatus::Indifferent
        }
    }

    pub fn is_saved(&self, playlist_id: &str) -> bool {
        contains(&self.state.saved, playlist_id)
    }

    pub fn is_subscribed(&self, artist_id: &str) -> bool {
        contains(&self.state.subscribed, artist_id)
    }

    pub fn is_own(&self, playlist_id: &str) -> bool {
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
        self.save();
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
        self.save();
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
        self.save();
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
        self.save();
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
        self.save();
        true
    }

    pub fn own_playlists(&self) -> Vec<Playlist> {
        self.state.playlists.iter().map(OwnPlaylist::to_playlist).collect()
    }

    pub fn liked_songs(&self) -> Playlist {
        Playlist {
            id: LIKED_ID.into(),
            title: "Liked Music".into(),
            description: "Songs you like end up here.".into(),
            moods: &[],
            tracks: tracks_of(&self.state.liked),
        }
    }

    /// The listener's collection: liked songs, own playlists, then saved ones.
    pub fn playlists(&self) -> Vec<Playlist> {
        let mut playlists = vec![self.liked_songs()];
        playlists.extend(self.own_playlists());
        playlists.extend(self.saved_ids().filter_map(playlist_by_id).cloned());
        playlists
    }

    /// Any playlist by id: the catalog's, the listener's, or liked songs.
    pub fn playlist(&self, id: &str) -> Option<Playlist> {
        if id == LIKED_ID {
            return Some(self.liked_songs());
        }
        let own = self.state.playlists.iter().find(|playlist| playlist.id == id);
        own.map(OwnPlaylist::to_playlist).or_else(|| playlist_by_id(id).cloned())
    }

    /// Who a playlist is credited to.
    pub fn owner_of(&self, id: &str) -> &'static str {
        if id == LIKED_ID {
            "Auto playlist"
        } else if self.is_own(id) {
            "You"
        } else {
            "Avocado"
        }
    }

    pub fn saved_ids(&self) -> impl Iterator<Item = &str> {
        self.state.saved.iter().map(String::as_str)
    }

    pub fn subscriptions(&self) -> impl Iterator<Item = &'static Artist> {
        self.state.subscribed.iter().filter_map(|id| artist_by_id(id))
    }
}

fn load(file: &Path) -> io::Result<State> {
    match fs::read(file) {
        Ok(json) => Ok(serde_json::from_slice(&json)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(State::default()),
        Err(error) => Err(error),
    }
}

/// Written beside the file and moved over it, so a crash never leaves half a library.
fn store(file: &Path, state: &State) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let temporary = with_suffix(file, ".tmp");
    fs::write(&temporary, serde_json::to_vec_pretty(state)?)?;
    fs::rename(&temporary, file)
}

fn with_suffix(file: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(file);
    name.push(suffix);
    name.into()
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
