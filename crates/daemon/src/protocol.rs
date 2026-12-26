//! What goes over the WebSocket: commands one way, events the other. Pages go over HTTP, in the InnerTube format.
use std::{fmt, str::FromStr, sync::Arc, time::Duration};

use avocado_innertube::{LikeTarget, WatchEndpoint};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Where pages and songs come from. `AVOCADO_SOURCE` decides, when the process starts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// The invented one.
    Catalog,
    /// Recorded responses.
    Fixtures,
    /// YouTube Music itself, signed out.
    #[default]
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

/// Playback speeds to choose from. Anything from the first to the last is possible.
pub const SPEEDS: [f64; 8] = [0.25, 0.5, 0.75, 1., 1.25, 1.5, 1.75, 2.];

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
    /// After any row, or at the start.
    Insert {
        target: LikeTarget,
        after: Option<ItemId>,
        play: bool,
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
    /// Back to the start of the song, and lets go of it.
    Stop,
    /// These two start playing.
    Next,
    Previous,
    /// These two leave a paused player paused.
    SkipNext,
    SkipPrevious,
    Seek(f64),
    SeekBy(f64),
    SetShuffle(bool),
    SetRepeat(Repeat),
    CycleRepeat,
    /// Limited to what [`SPEEDS`] covers.
    SetSpeed(f64),
    SetAutoplay(bool),
    SetVolume {
        volume: f32,
        muted: bool,
    },
    /// The end of the queue is in view.
    LoadMore,
    Components(ComponentsCommand),
    Prefer(Preference),
    /// Lyrics, Related and so on are wanted for the current song.
    RefreshTabs,
    /// Brings the window forward, or opens it. The token allows that on Wayland.
    Show {
        token: Option<String>,
    },
    SetFullscreen(bool),
    /// From a window: whether it fills the screen.
    WindowIsFullscreen(bool),
    Quit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Event {
    Queue(Arc<QueueState>),
    Status(Status),
    Tabs(Arc<Tabs>),
    Components(Arc<ComponentsState>),
    Preferences(Preferences),
    /// A new queue was loaded on request.
    Loaded,
    Toast(String),
    Show {
        token: Option<String>,
    },
    /// The window should fill the screen, or stop doing so.
    Fullscreen(bool),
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
    /// Not merely paused: playing starts the song over.
    pub stopped: bool,
    /// Wants to play but is waiting for sound.
    pub buffering: bool,
    pub position: f64,
    pub duration: f64,
    /// 1 is normal.
    pub speed: f64,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub autoplay: bool,
    pub volume: f32,
    pub muted: bool,
    pub has_next: bool,
}
impl Status {
    /// The position moves on by itself between two reports.
    pub fn position_after(&self, elapsed: Duration) -> f64 {
        let moving = self.playing && !self.loading && !self.buffering;
        let since = if moving { elapsed.as_secs_f64() * self.speed } else { 0. };
        (self.position + since).min(self.duration.max(0.))
    }
}

/// `tabRenderer` nodes of the player page, without the queue's own.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Tabs {
    pub video_id: Option<String>,
    pub tabs: Vec<Value>,
}

/// What a window shows, for the next one to go on with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct View {
    /// Only windows know what it means.
    pub state: Value,
    /// Which pages it still has.
    pub pages: Vec<u64>,
}
/// Of a page: its beginning, or what `continuation` led to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part<T = Value> {
    pub continuation: Option<String>,
    pub answer: T,
}

pub const LONGEST_CROSSFADE: u8 = 12;

/// What the listener chose in the settings, apart from what the player's own buttons change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    /// The queue is there again after a restart.
    pub resume: bool,
    /// Without a window too.
    pub keep_playing: bool,
    /// A notification for each song.
    pub notify: bool,
    /// Loud songs are turned down.
    pub even_loudness: bool,
    /// Seconds in which a song goes over into the next one. 0 for not at all.
    pub crossfade: u8,
}
impl Default for Preferences {
    fn default() -> Self {
        Self { resume: true, keep_playing: true, notify: false, even_loudness: true, crossfade: 0 }
    }
}
/// A change to one of the [`Preferences`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preference {
    Resume(bool),
    KeepPlaying(bool),
    Notify(bool),
    EvenLoudness(bool),
    /// Up to [`LONGEST_CROSSFADE`].
    Crossfade(u8),
}

/// About the programs that find songs, which are installed apart from this one. They are told apart by their ids.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ComponentsCommand {
    /// Looks for updates and installs them.
    Check,
    /// The newest version, even if it is there already.
    Install(String),
    GoBack(String),
    SetAutomatic(bool),
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ComponentsState {
    /// The source needs them.
    pub used: bool,
    pub automatic: bool,
    /// Being installed, or looked for.
    pub checking: bool,
    /// When that last worked, in seconds since 1970.
    pub checked: Option<u64>,
    /// Why it didn't.
    pub problem: Option<String>,
    /// Songs have to wait for the first installation.
    pub getting_ready: bool,
    pub components: Vec<Component>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Component {
    pub id: String,
    pub name: String,
    pub purpose: String,
    pub version: Option<String>,
    /// Can be gone back to.
    pub previous: Option<String>,
    /// In bytes, on the disk.
    pub size: Option<u64>,
    pub state: ComponentState,
}
/// While it is updated, and if that fails, the old version goes on working.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ComponentState {
    Missing,
    /// In percent.
    Downloading(u8),
    Preparing,
    Ready,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Health {
    pub build: String,
    pub source: Source,
    pub windows: usize,
}
