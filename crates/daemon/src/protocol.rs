//! What goes over the WebSocket: commands one way, events the other. Pages go over HTTP, in the InnerTube format.
use std::{fmt, str::FromStr, sync::Arc};

use avocado_innertube::{LikeTarget, WatchEndpoint};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Where pages and songs come from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// The invented one.
    #[default]
    Catalog,
    /// Recorded responses. Only through `AVOCADO_SOURCE`.
    Fixtures,
    /// YouTube Music itself, signed out.
    Live,
}
impl FromStr for Source {
    type Err = String;
    fn from_str(name: &str) -> Result<Self, String> {
        match name.trim().to_ascii_lowercase().as_str() {
            "catalog" => Ok(Self::Catalog),
            "fixtures" => Ok(Self::Fixtures),
            "live" => Ok(Self::Live),
            _ => Err(format!("unknown source “{name}”: use catalog, fixtures or live")),
        }
    }
}
impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Catalog => "catalog",
            Self::Fixtures => "fixtures",
            Self::Live => "live",
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Repeat {
    #[default]
    None,
    All,
    One,
}

/// Tells rows of the queue apart: the same song can be in it twice.
pub type ItemId = u64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// Replaces the queue.
    Load(WatchEndpoint),
    /// A station chip: keeps what is playing and replaces what comes after.
    Retune(WatchEndpoint),
    Add {
        target: LikeTarget,
        next: bool,
    },
    Remove(ItemId),
    Move {
        item: ItemId,
        to: usize,
    },
    Jump(ItemId),
    Toggle,
    Play,
    Pause,
    Next,
    Previous,
    Seek(f64),
    SeekBy(f64),
    Shuffle,
    CycleRepeat,
    SetAutoplay(bool),
    SetVolume {
        volume: f32,
        muted: bool,
    },
    /// The end of the queue is in view.
    LoadMore,
    /// Lyrics, Related and so on are wanted for the current song.
    RefreshTabs,
    SetSource(Source),
    /// Brings the window forward, or opens it. The token allows that on Wayland.
    Show {
        token: Option<String>,
    },
    Quit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Event {
    Queue(Arc<QueueState>),
    Status(Status),
    Tabs(Arc<Tabs>),
    /// A new queue was loaded on request.
    Loaded,
    Toast(String),
    /// Everything on screen is from another source now.
    Source {
        source: Source,
        locked: bool,
    },
    Show {
        token: Option<String>,
    },
    Quit,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct QueueState {
    pub items: Vec<QueueItem>,
    pub playlist_id: Option<String>,
    /// A station: it has no end.
    pub is_infinite: bool,
    pub has_automix: bool,
    pub has_more: bool,
    /// `musicQueueHeaderRenderer` and `chipCloudRenderer` data, as they came.
    pub header: Value,
    pub chips: Value,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueueItem {
    pub id: ItemId,
    /// `playlistPanelVideoRenderer` data, as it came.
    pub data: Arc<Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub current: Option<ItemId>,
    pub loading: bool,
    pub playing: bool,
    /// Wants to play but is waiting for sound.
    pub buffering: bool,
    pub position: f64,
    pub duration: f64,
    pub repeat: Repeat,
    pub autoplay: bool,
    pub volume: f32,
    pub muted: bool,
    pub has_next: bool,
}

/// `tabRenderer` nodes of the player page, without the queue's own.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Tabs {
    pub video_id: Option<String>,
    pub tabs: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Health {
    pub build: String,
    /// From `AVOCADO_SOURCE`.
    pub forced_source: Option<Source>,
    pub windows: usize,
}
