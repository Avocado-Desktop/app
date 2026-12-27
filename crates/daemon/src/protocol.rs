//! What goes over the WebSocket: commands one way, events the other. Pages go over HTTP, in the InnerTube format.
use std::{fmt, sync::Arc, time::Duration};

use avocado_innertube::{LikeTarget, WatchEndpoint};
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    Package(PackageCommand),
    Task(TaskCommand),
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
    Package(Arc<PackageState>),
    /// All that are going on, and the finished ones, newest first.
    Tasks(Arc<Vec<Task>>),
    Preferences(Preferences),
    Profiles(Arc<ProfilesState>),
    /// It changed on the server that has it.
    Library,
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
    /// The current song has more to see than its cover.
    #[serde(default)]
    pub video: Option<Shape>,
}
/// In pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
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

/// What Avocado has on the disk, in bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Storage {
    /// How many songs and videos are kept, and what they take.
    pub files: u64,
    pub cache_bytes: u64,
    /// What is known of songs and pages.
    pub page_bytes: u64,
    /// The files of all profiles.
    pub profile_bytes: u64,
}

/// What the listener chose in the settings, apart from what the player's own buttons change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    /// The queue is there again after a restart.
    pub resume: bool,
    /// Without a window too. All profiles share it.
    pub keep_playing: bool,
    /// Megabytes that songs and videos may take on the disk, or 0 for no limit. Shared, too.
    pub cache_limit: u32,
    /// A notification for each song.
    pub notify: bool,
    /// Loud songs are turned down.
    pub even_loudness: bool,
    /// Seconds in which a song goes over into the next one. 0 for not at all.
    pub crossfade: u8,
    /// Songs that have a video start with it instead of the cover.
    pub video: bool,
    pub start: StartPage,
    /// Only with a server of one's own: it hears what is played.
    pub scrobble: bool,
    /// Also only there: a dislike is a rating of 1 star.
    pub dislikes_as_star: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            resume: true,
            keep_playing: true,
            cache_limit: 1000,
            notify: false,
            even_loudness: true,
            crossfade: 0,
            video: false,
            start: StartPage::Home,
            scrobble: true,
            dislikes_as_star: false,
        }
    }
}
/// A change to one of the [`Preferences`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preference {
    Resume(bool),
    KeepPlaying(bool),
    CacheLimit(u32),
    Notify(bool),
    EvenLoudness(bool),
    /// Up to [`LONGEST_CROSSFADE`].
    Crossfade(u8),
    Video(bool),
    Start(StartPage),
    Scrobble(bool),
    DislikesAsStar(bool),
}

/// The page that a new window shows, unless it can go on where the last one was closed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartPage {
    #[default]
    Home,
    Explore,
    Library,
}

/// What a new window needs before it shows anything.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Welcome {
    /// Where the last one was closed.
    pub view: Option<View>,
    pub start: StartPage,
    pub profiles: Arc<ProfilesState>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProfilesState {
    /// Empty only before the first is told.
    pub profiles: Vec<Profile>,
    /// The id of one of them.
    pub current: String,
    pub cover: Option<Cover>,
    /// Whose library the current one shows, such as "me on music.example.com". None for one that is kept here, or while covered.
    pub account: Option<String>,
    /// Google ended the login of the current one. What was seen of its library can still be read.
    pub signed_out: bool,
    /// The system can keep keys. Without that, a profile with an account needs a PIN.
    pub has_keyring: bool,
}
/// Where the music of a profile comes from. This never changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProfileKind {
    /// YouTube Music, signed out. The library is on this computer.
    #[default]
    Local,
    Subsonic,
    /// YouTube Music, signed in. The library is there.
    Google,
}
/// To sign in to a music server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewLogin {
    pub address: String,
    /// Empty for an API key.
    pub user: String,
    pub secret: Pin,
    pub is_key: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub color: Color,
    /// The address of the account's picture, if it has one.
    pub photo: Option<String>,
    pub has_pin: bool,
    pub kind: ProfileKind,
}
/// Why nothing of the current profile can be seen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Cover {
    /// It wants its PIN.
    Pin,
    /// It could not be opened.
    Problem(String),
}
/// To tell profiles apart at a glance.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Color {
    #[default]
    Green,
    Blue,
    Violet,
    Pink,
    Red,
    Orange,
}
impl Color {
    pub const ALL: [Self; 6] = [Self::Green, Self::Blue, Self::Violet, Self::Pink, Self::Red, Self::Orange];
}

pub const SHORTEST_PIN: usize = 4;
/// Never shown, not even in a log.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Pin(pub String);
impl fmt::Debug for Pin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Pin(…)")
    }
}

/// Unlike a [`Command`], each has an answer: whether it worked, and why not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ProfileRequest {
    /// Pauses, and goes over to another one. If that has a PIN, it stays covered until [`Unlock`](Self::Unlock).
    Open(String),
    Lock,
    /// The current one.
    Unlock(Pin),
    /// An empty one, which is opened.
    Create {
        name: String,
        color: Color,
    },
    /// One for an account on a server, which is opened. If it answers with `{ "readable": true }`, nothing was done: the login can only
    /// be sent so that others in the network can read it. `anyway` allows that.
    Connect {
        name: String,
        color: Color,
        login: NewLogin,
        /// Needed if the system can't keep keys.
        pin: Option<Pin>,
        anyway: bool,
    },
    /// Again, to the same account of the current one, with the same answers.
    SignIn {
        login: NewLogin,
        anyway: bool,
    },
    /// Opens a window with Google's page, and answers when that is closed: with the channels there, `{ "channels": [Channel] }`, or
    /// `{ "cancelled": true }`. Takes as long as the listener does, and longer the first time, since the window is installed then.
    OpenGoogle,
    /// Closes that window, or ends the login that came from it. May answer with a note, as [`Delete`](Self::Delete) does.
    CancelGoogle,
    /// A profile for one of these channels, by its place, which is opened.
    ConnectGoogle {
        channel: usize,
        name: String,
        color: Color,
        /// Needed if the system can't keep keys.
        pin: Option<Pin>,
    },
    /// The window again, for the same channel of the current one. May answer with `{ "cancelled": true }` too.
    OpenGoogleAgain,
    /// Ends the login of the current one at Google too. The profile stays.
    SignOut,
    /// Answers with how many songs are disliked: `{ "count": 3 }`.
    CountDislikes,
    Change {
        id: String,
        name: String,
        color: Color,
    },
    /// Of the current one. `old` is needed if it has one, and without `new` it has none afterwards.
    SetPin {
        old: Option<Pin>,
        new: Option<Pin>,
    },
    /// With everything in it. A login is ended before. If Google couldn't be told, the answer says so: `{ "note": "…" }`.
    Delete(String),
    /// Answers with the library of the current one.
    Export,
    /// Into a new one, which is opened.
    Import(Value),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TaskId {
    /// Written down in the profile.
    Own(i64),
    /// All that has to do with components is one.
    Components,
}
/// What it is about, for what shows its progress elsewhere too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskKind {
    Components,
    /// Finds out what songs, albums, playlists and artists are that a library knows only by their ids.
    Details,
    /// Copies a library from its server.
    Library,
    /// The same later, to see what changed.
    Refresh,
    /// Rates disliked songs on the server.
    Dislikes,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TaskCommand {
    Pause(TaskId),
    Resume(TaskId),
    /// What is done stays done.
    Stop(TaskId),
    /// What failed, and what was left when it was stopped.
    Retry(TaskId),
    /// Forgets what is finished.
    Clear,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TaskState {
    /// For its turn.
    Waiting,
    Running,
    Paused,
    /// Goes on by itself, once this is over.
    Held(String),
    Stopped,
    Done,
}
/// Work in the background that takes longer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: TaskId,
    pub kind: TaskKind,
    pub title: String,
    pub state: TaskState,
    pub done: usize,
    pub failed: usize,
    /// None: nobody knows.
    pub total: Option<usize>,
    /// The first of them.
    pub problems: Vec<Problem>,
    /// It can be paused and stopped.
    pub controls: bool,
    /// Happens all the time, and is of little interest.
    pub routine: bool,
}
impl Task {
    pub fn is_finished(&self) -> bool {
        matches!(self.state, TaskState::Stopped | TaskState::Done)
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    pub what: String,
    pub why: String,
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
    /// Made by others, and only there because components run in it.
    pub is_dependency: bool,
    pub version: Option<String>,
    /// Can be gone back to.
    pub previous: Option<String>,
    /// In bytes, on the disk.
    pub size: Option<u64>,
    /// Comes with this build of Avocado, and is updated with it.
    pub is_given: bool,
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

/// About the program itself, if it is an AppImage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PackageCommand {
    /// Looks for a new version, and downloads it.
    Check,
    /// With the version that is ready.
    Restart,
    /// To the version before, and restarts with it.
    GoBack,
    SetAutomatic(bool),
    SetInMenu(bool),
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageState {
    /// It is an AppImage. Others are updated by what installed them.
    pub used: bool,
    pub version: String,
    pub automatic: bool,
    /// The menu of apps has an entry for it.
    pub in_menu: bool,
    pub checking: bool,
    /// When that last worked, in seconds since 1970.
    pub checked: Option<u64>,
    /// In percent.
    pub downloading: Option<u8>,
    /// A version that the next start will bring.
    pub ready: Option<String>,
    /// Can be gone back to.
    pub previous: Option<String>,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Health {
    pub build: String,
    pub windows: usize,
}
