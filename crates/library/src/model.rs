use serde::{Deserialize, Serialize};
use serde_json::Value;

/// YouTube Music's own id for the liked songs playlist.
pub const LIKED_ID: &str = "LM";

/// A name, and the page it leads to if there is one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}
impl Link {
    pub fn new(name: impl Into<String>, id: impl Into<String>) -> Self {
        Self { name: name.into(), id: Some(id.into()) }
    }
}

/// Covers, here and below, are `{ "thumbnails": […] }` as the format has them. Null if there is none.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Song {
    pub video_id: String,
    pub title: String,
    pub seconds: Option<u32>,
    pub artists: Vec<Link>,
    pub album: Option<Link>,
    pub year: Option<String>,
    pub cover: Value,
    pub explicit: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Album {
    /// Of its page.
    pub id: String,
    /// Of its songs, as a queue.
    pub playlist_id: String,
    pub title: String,
    pub year: Option<String>,
    pub artists: Vec<Link>,
    pub cover: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Artist {
    pub id: String,
    pub name: String,
    /// "5.8M monthly audience"
    pub audience: Option<String>,
    pub cover: Value,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaylistKind {
    /// The songs with a thumbs up.
    Liked,
    /// Made by the listener.
    Own,
    #[default]
    Other,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Playlist {
    pub id: String,
    pub kind: PlaylistKind,
    pub title: String,
    pub description: String,
    /// Whose it is.
    pub owner: String,
    /// How many songs it has, if that is known.
    pub count: Option<usize>,
    pub cover: Value,
    /// Whether others can open it.
    pub shared: bool,
}
impl Playlist {
    pub fn is_empty(&self) -> bool {
        self.count == Some(0)
    }
}
