use std::collections::{HashMap, HashSet};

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

/// What the listener thinks of things, as far as pages show it on them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Marks {
    /// By video id. True for likes, false for dislikes.
    pub ratings: HashMap<String, bool>,
    /// Playlist ids, albums included.
    pub saved: HashSet<String>,
    /// Ids of artists.
    pub subscribed: HashSet<String>,
    /// Ids of the listener's own playlists.
    pub own: HashSet<String>,
}

impl Marks {
    pub fn like_status(&self, video_id: &str) -> LikeStatus {
        match self.ratings.get(video_id) {
            Some(true) => LikeStatus::Like,
            Some(false) => LikeStatus::Dislike,
            None => LikeStatus::Indifferent,
        }
    }
    pub fn is_saved(&self, playlist_id: &str) -> bool {
        self.saved.contains(playlist_id)
    }
    pub fn is_subscribed(&self, artist_id: &str) -> bool {
        self.subscribed.contains(artist_id)
    }
    pub fn is_own(&self, playlist_id: &str) -> bool {
        self.own.contains(playlist_id)
    }
}
