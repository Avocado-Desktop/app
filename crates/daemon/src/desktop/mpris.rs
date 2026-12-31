//! Media keys, and everything else on the desktop that shows or controls what plays: MPRIS 2.2 over D-Bus, all four interfaces.
//! <https://specifications.freedesktop.org/mpris-spec/latest/>
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

use avocado_innertube::{LikeStatus, LikeTarget, WatchEndpoint};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{broadcast::error::RecvError, watch};
use zbus::{
    Connection, ObjectPath, OwnedObjectPath, OwnedVariant, Type, Variant,
    connection::Builder,
    fdo::{self, Properties, RequestNameFlags},
    interface,
    object_server::{Interface, InterfaceRef, SignalEmitter},
};

use super::linux::{COVER_SIZE, cover_file};
use crate::{
    backend::{Backend, Edit},
    instance::write_atomically,
    player::{Handle, Now},
    protocol::{Command, ItemId, QueueItem, Repeat, SPEEDS},
    queue::{END, Song},
};

const NAME: &str = "org.mpris.MediaPlayer2.avocado";
const PATH: &str = "/org/mpris/MediaPlayer2";
const NO_TRACK: ObjectPath<'static> = ObjectPath::from_static_str_unchecked("/org/mpris/MediaPlayer2/TrackList/NoTrack");
/// The specification keeps `/org/mpris` for itself.
const TRACKS: &str = "/io/github/avocado/track/";
const PLAYLISTS: &str = "/io/github/avocado/playlist/";
const MICROSECONDS: f64 = 1e6;
/// With more changes than this at once, the track list counts as replaced.
const FEW: usize = 20;

type Metadata = HashMap<&'static str, OwnedVariant>;

/// Appears on the bus and follows the player for as long as it runs.
pub async fn start(bus: Builder<'_>, player: Handle, backend: Arc<Backend>, covers: PathBuf) -> zbus::Result<Connection> {
    let edits = backend.edits();
    let library = RwLock::new(Library { playlists: playlists(&backend, &covers).await, ratings: HashMap::new(), lyrics: None });
    let desk = Arc::new(Desk { now: player.now(), player, backend, covers, library });
    let bus = bus
        .serve_at(PATH, Root(desk.clone()))
        .serve_at(PATH, Player(desk.clone()))
        .serve_at(PATH, TrackList(desk.clone()))
        .serve_at(PATH, Playlists(desk.clone()))
        .build()
        .await?;
    let server = bus.object_server();
    let follower = Follower {
        root: Followed::new(server.interface(PATH).await?).await?,
        player: Followed::new(server.interface(PATH).await?).await?,
        tracks: Followed::new(server.interface(PATH).await?).await?,
        playlists: Followed::new(server.interface(PATH).await?).await?,
        desk,
    };
    // Last, so that whoever sees the name finds everything there
    match bus.request_name_with_flags(NAME, RequestNameFlags::DO_NOT_QUEUE).await {
        Err(zbus::Error::NameTaken) => {
            let name = format!("{NAME}.instance{}", std::process::id());
            bus.request_name_with_flags(name, RequestNameFlags::DO_NOT_QUEUE).await?;
        }
        result => _ = result?,
    }
    tokio::spawn(follower.run(edits));
    Ok(bus)
}

/// What the interfaces share: what plays, and what is known of the library.
struct Desk {
    player: Handle,
    now: watch::Receiver<Now>,
    backend: Arc<Backend>,
    covers: PathBuf,
    library: RwLock<Library>,
}
struct Library {
    playlists: Vec<Playlist>,
    /// Given since the start; rows of the queue tell what was there before.
    ratings: HashMap<String, LikeStatus>,
    /// Of the last song whose lyrics were opened, by its id. They aren't asked for otherwise.
    lyrics: Option<(String, String)>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
struct Playlist {
    path: OwnedObjectPath,
    name: String,
    icon: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
struct MaybePlaylist {
    valid: bool,
    playlist: Playlist,
}

impl Desk {
    fn now(&self) -> Now {
        let now = self.now.borrow().clone();
        // Only the song that plays is told then
        if now.locked { Now { queue: Arc::default(), tabs: Arc::default(), ..now } } else { now }
    }
    fn library(&self) -> std::sync::RwLockReadGuard<'_, Library> {
        self.library.read().unwrap_or_else(|e| e.into_inner())
    }
    async fn obey(&self, command: Command) {
        self.player.obey(command).await;
    }

    async fn metadata(&self, song: &Song, seconds: f64) -> Metadata {
        let mut data = Metadata::new();
        let mut put = |name, value: Variant<'static>| {
            // Fails only for file descriptors
            if let Ok(value) = OwnedVariant::try_from(value) {
                data.insert(name, value);
            }
        };
        let byline = Byline::of(song);
        put("mpris:trackid", ObjectPath::from(track(song.id)).into());
        put("xesam:title", song.text("title").into());
        if let Some(link) = self.backend.session().and_then(|session| session.link(&format!("/watch?v={}", song.video_id))) {
            put("xesam:url", link.into());
        }
        if seconds > 0. {
            put("mpris:length", microseconds(seconds).into());
        }
        if !byline.artists.is_empty() {
            put("xesam:artist", byline.artists.into());
        }
        if let Some(album) = byline.album {
            put("xesam:album", album.into());
        }
        if let Some(year) = byline.year {
            put("xesam:contentCreated", year.into());
        }
        let lyrics = self.library().lyrics.clone().filter(|(video_id, _)| *video_id == song.video_id);
        if let Some((_, words)) = lyrics {
            put("xesam:asText", words.into());
        }
        let rating = self.library().ratings.get(&song.video_id).copied().or_else(|| rating_of(song));
        match rating {
            Some(LikeStatus::Like) => put("xesam:userRating", 1f64.into()),
            Some(LikeStatus::Dislike) => put("xesam:userRating", 0f64.into()),
            _ => {}
        }
        // There is a file only for the one that plays
        let is_current = self.now.borrow().song.as_ref().is_some_and(|now| now.id == song.id);
        let url = song.cover().filter(|url| is_current || !url.starts_with(OF_SERVER));
        if let Some(cover) = cover(url, &self.backend, &self.covers).await {
            put("mpris:artUrl", cover.into());
        }
        data
    }

    /// What a link of the app, or of YouTube, leads to.
    fn target(&self, uri: &str) -> fdo::Result<WatchEndpoint> {
        let schemes = self.schemes();
        let target = url::Url::parse(uri).ok().filter(|url| schemes.contains(&url.scheme())).and_then(|url| watch_of(&url));
        target.ok_or_else(|| fdo::Error::NotSupported("Only links to a song or a playlist can be opened.".into()))
    }
    fn schemes(&self) -> &'static [&'static str] {
        &["https", "http"]
    }
}

struct Root(Arc<Desk>);
#[interface(name = "org.mpris.MediaPlayer2", spawn = false, introspection_docs = false)]
impl Root {
    async fn raise(&self) {
        self.0.obey(Command::Show { token: None }).await;
    }
    async fn quit(&self) {
        self.0.obey(Command::Quit).await;
    }
    #[zbus(property)]
    fn can_quit(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn fullscreen(&self) -> bool {
        self.0.now().fullscreen == Some(true)
    }
    #[zbus(property)]
    async fn set_fullscreen(&self, on: bool) -> fdo::Result<()> {
        if self.0.now().fullscreen.is_none() {
            return Err(fdo::Error::NotSupported("No window is open.".into()));
        }
        self.0.obey(Command::SetFullscreen(on)).await;
        Ok(())
    }
    #[zbus(property)]
    fn can_set_fullscreen(&self) -> bool {
        self.0.now().fullscreen.is_some()
    }
    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn identity(&self) -> &str {
        "Avocado"
    }
    #[zbus(property)]
    fn desktop_entry(&self) -> &str {
        crate::instance::app_id()
    }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<&str> {
        self.0.schemes().to_vec()
    }
    /// Links lead to pages, not to files.
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<&str> {
        vec![]
    }
}

struct Player(Arc<Desk>);
#[interface(name = "org.mpris.MediaPlayer2.Player", spawn = false, introspection_docs = false)]
impl Player {
    async fn next(&self) {
        self.0.obey(Command::SkipNext).await;
    }
    async fn previous(&self) {
        self.0.obey(Command::SkipPrevious).await;
    }
    async fn pause(&self) {
        self.0.obey(Command::Pause).await;
    }
    async fn play_pause(&self) {
        self.0.obey(Command::Toggle).await;
    }
    async fn stop(&self) {
        self.0.obey(Command::Stop).await;
    }
    async fn play(&self) {
        self.0.obey(Command::Play).await;
    }
    async fn seek(&self, offset: i64) {
        let now = self.0.now();
        let to = now.position() + offset as f64 / MICROSECONDS;
        // Past the end means the next song
        let command = if to > now.status.duration { Command::SkipNext } else { Command::Seek(to) };
        self.0.obey(command).await;
    }
    async fn set_position(&self, track_id: ObjectPath<'_>, position: i64) {
        let now = self.0.now();
        // About a song that is over, or a place that isn't in it
        let is_current = now.status.current.is_some_and(|id| row_of(&track_id) == Some(id));
        if is_current && (0..=microseconds(now.status.duration)).contains(&position) {
            self.0.obey(Command::Seek(position as f64 / MICROSECONDS)).await;
        }
    }
    async fn open_uri(&self, uri: &str) -> fdo::Result<()> {
        let target = self.0.target(uri)?;
        self.0.obey(Command::Load(target)).await;
        Ok(())
    }
    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> &str {
        let Now { status, .. } = self.0.now();
        match (status.current, status.playing) {
            (Some(_), true) => "Playing",
            (Some(_), false) if !status.stopped => "Paused",
            _ => "Stopped",
        }
    }
    #[zbus(property)]
    fn loop_status(&self) -> &str {
        match self.0.now().status.repeat {
            Repeat::None => "None",
            Repeat::One => "Track",
            Repeat::All => "Playlist",
        }
    }
    #[zbus(property)]
    async fn set_loop_status(&self, status: &str) -> fdo::Result<()> {
        let repeat = match status {
            "None" => Repeat::None,
            "Track" => Repeat::One,
            "Playlist" => Repeat::All,
            _ => return Err(fdo::Error::InvalidArgs("LoopStatus is None, Track or Playlist.".into())),
        };
        self.0.obey(Command::SetRepeat(repeat)).await;
        Ok(())
    }
    #[zbus(property)]
    fn rate(&self) -> f64 {
        self.0.now().status.speed
    }
    #[zbus(property)]
    async fn set_rate(&self, rate: f64) {
        self.0.obey(if rate == 0. { Command::Pause } else { Command::SetSpeed(rate) }).await;
    }
    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        SPEEDS[0]
    }
    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        SPEEDS[SPEEDS.len() - 1]
    }
    #[zbus(property)]
    fn shuffle(&self) -> bool {
        self.0.now().status.shuffle
    }
    #[zbus(property)]
    async fn set_shuffle(&self, on: bool) {
        self.0.obey(Command::SetShuffle(on)).await;
    }
    #[zbus(property)]
    async fn metadata(&self) -> Metadata {
        let now = self.0.now();
        match &now.song {
            Some(song) => self.0.metadata(song, now.status.duration).await,
            None => Metadata::new(),
        }
    }
    #[zbus(property)]
    fn volume(&self) -> f64 {
        let Now { status, .. } = self.0.now();
        if status.muted { 0. } else { f64::from(status.volume) / 100. }
    }
    #[zbus(property)]
    async fn set_volume(&self, volume: f64) {
        self.0.obey(Command::SetVolume { volume: volume.clamp(0., 1.) as f32 * 100., muted: false }).await;
    }
    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        microseconds(self.0.now().position())
    }
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        self.0.now().status.has_next
    }
    /// On the first song it goes back to the start.
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        self.has_song()
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        self.has_song()
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        self.has_song()
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        self.has_song()
    }
    #[zbus(property(emits_changed_signal = "false"))]
    fn can_control(&self) -> bool {
        true
    }
}
impl Player {
    fn has_song(&self) -> bool {
        self.0.now().song.is_some()
    }
}

struct TrackList(Arc<Desk>);
#[interface(name = "org.mpris.MediaPlayer2.TrackList", spawn = false, introspection_docs = false)]
impl TrackList {
    async fn get_tracks_metadata(&self, track_ids: Vec<ObjectPath<'_>>) -> Vec<Metadata> {
        let now = self.0.now();
        let rows: HashMap<_, _> = now.queue.items.iter().map(|item| (track(item.id), item)).collect();
        let mut tracks = vec![];
        for item in track_ids.into_iter().filter_map(|path| rows.get(&OwnedObjectPath::from(path.into_owned()))) {
            tracks.push(self.row(item, &now).await);
        }
        tracks
    }
    async fn add_track(&self, uri: &str, after_track: ObjectPath<'_>, set_as_current: bool) -> fdo::Result<()> {
        let WatchEndpoint { video_id, playlist_id, .. } = self.0.target(uri)?;
        // A song named together with its playlist is only that song
        let target = LikeTarget { playlist_id: playlist_id.filter(|_| video_id.is_none()), video_id };
        let after = (after_track != NO_TRACK).then(|| row_of(&after_track).unwrap_or(END));
        self.0.obey(Command::Insert { target, after, play: set_as_current }).await;
        Ok(())
    }
    async fn remove_track(&self, track_id: ObjectPath<'_>) {
        if let Some(row) = row_of(&track_id) {
            self.0.obey(Command::Remove(row)).await;
        }
    }
    async fn go_to(&self, track_id: ObjectPath<'_>) {
        if let Some(row) = row_of(&track_id) {
            self.0.obey(Command::Jump(row)).await;
        }
    }
    #[zbus(signal)]
    async fn track_list_replaced(emitter: &SignalEmitter<'_>, tracks: Vec<OwnedObjectPath>, current: ObjectPath<'_>) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn track_added(emitter: &SignalEmitter<'_>, metadata: Metadata, after_track: ObjectPath<'_>) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn track_removed(emitter: &SignalEmitter<'_>, track_id: ObjectPath<'_>) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn track_metadata_changed(emitter: &SignalEmitter<'_>, track_id: ObjectPath<'_>, metadata: Metadata) -> zbus::Result<()>;

    #[zbus(property(emits_changed_signal = "invalidates"))]
    fn tracks(&self) -> Vec<OwnedObjectPath> {
        self.0.now().queue.items.iter().map(|item| track(item.id)).collect()
    }
    #[zbus(property)]
    fn can_edit_tracks(&self) -> bool {
        true
    }
}
impl TrackList {
    async fn row(&self, item: &QueueItem, now: &Now) -> Metadata {
        let song = Song { id: item.id, video_id: item.data["videoId"].as_str().unwrap_or_default().into(), data: item.data.clone() };
        // Known more exactly once it plays
        let seconds = if now.status.current == Some(item.id) { now.status.duration } else { song.seconds() };
        self.0.metadata(&song, seconds).await
    }
}

struct Playlists(Arc<Desk>);
#[interface(name = "org.mpris.MediaPlayer2.Playlists", spawn = false, introspection_docs = false)]
impl Playlists {
    async fn activate_playlist(&self, playlist_id: ObjectPath<'_>) -> fdo::Result<()> {
        let known = self.0.library().playlists.iter().any(|playlist| *playlist.path == playlist_id);
        let id = playlist_of(&playlist_id).filter(|_| known).ok_or_else(|| fdo::Error::InvalidArgs("There is no such playlist.".into()))?;
        self.0.obey(Command::Load(WatchEndpoint { playlist_id: Some(id), ..WatchEndpoint::default() })).await;
        Ok(())
    }
    fn get_playlists(&self, index: u32, max_count: u32, order: &str, reverse_order: bool) -> Vec<Playlist> {
        let mut playlists = self.0.library().playlists.clone();
        // Any other order is as the library has them
        if order == "Alphabetical" {
            playlists.sort_by_cached_key(|playlist| playlist.name.to_lowercase());
        }
        if reverse_order {
            playlists.reverse();
        }
        playlists.into_iter().skip(index as usize).take(max_count as usize).collect()
    }
    #[zbus(signal)]
    async fn playlist_changed(emitter: &SignalEmitter<'_>, playlist: Playlist) -> zbus::Result<()>;

    #[zbus(property)]
    fn playlist_count(&self) -> u32 {
        self.0.library().playlists.len() as u32
    }
    #[zbus(property)]
    fn orderings(&self) -> Vec<&str> {
        vec!["Alphabetical", "User"]
    }
    #[zbus(property)]
    fn active_playlist(&self) -> MaybePlaylist {
        let path = self.0.now().queue.playlist_id.as_deref().map(playlist_path);
        let active = path.and_then(|path| self.0.library().playlists.iter().find(|playlist| playlist.path == path).cloned());
        let none = || Playlist { path: ObjectPath::from_static_str_unchecked("/").into(), name: String::new(), icon: String::new() };
        MaybePlaylist { valid: active.is_some(), playlist: active.unwrap_or_else(none) }
    }
}

/// An interface, and its properties as they were last told.
struct Followed<I> {
    interface: InterfaceRef<I>,
    told: HashMap<String, OwnedVariant>,
}
impl<I: Interface> Followed<I> {
    async fn new(interface: InterfaceRef<I>) -> zbus::Result<Self> {
        let mut this = Self { interface, told: HashMap::new() };
        this.told = this.read().await?;
        Ok(this)
    }
    fn emitter(&self) -> &SignalEmitter<'static> {
        self.interface.signal_emitter()
    }
    async fn read(&self) -> zbus::Result<HashMap<String, OwnedVariant>> {
        let bus = self.emitter().connection();
        Ok(self.interface.get().await.get_all(bus.object_server(), bus, None, self.emitter()).await?)
    }
    /// Tells what changed, all at once.
    async fn update(&mut self) -> zbus::Result<()> {
        let now = self.read().await?;
        let is_new = |(name, value): &(&String, &OwnedVariant)| *name != "Position" && self.told.get(*name) != Some(value);
        // Too long to be sent along each time, says the specification
        let (invalidated, changed): (Vec<_>, Vec<_>) = now.iter().filter(is_new).partition(|(name, _)| *name == "Tracks");
        if !(invalidated.is_empty() && changed.is_empty()) {
            let changed = changed.into_iter().map(|(name, value)| Ok((name.as_str(), Variant::try_from(value)?)));
            let invalidated: Vec<_> = invalidated.into_iter().map(|(name, _)| name.as_str()).collect();
            let changed = changed.collect::<zbus::Result<_>>()?;
            Properties::properties_changed(self.emitter(), I::name(), changed, Cow::from(invalidated)).await?;
        }
        self.told = now;
        Ok(())
    }
}

/// Turns what happens in the player into signals.
struct Follower {
    desk: Arc<Desk>,
    root: Followed<Root>,
    player: Followed<Player>,
    tracks: Followed<TrackList>,
    playlists: Followed<Playlists>,
}
impl Follower {
    async fn run(mut self, mut edits: tokio::sync::broadcast::Receiver<Edit>) {
        let mut now = self.desk.now.clone();
        let mut before = self.desk.now();
        loop {
            // Fails only when D-Bus went away, and then there is nobody to tell
            if let Err(error) = self.tell(&mut before).await {
                return tracing::warn!("Media keys and controls stopped working: {error}");
            }
            tokio::select! {
                changed = now.changed() => if changed.is_err() { return },
                edit = edits.recv() => match edit {
                    Ok(Edit::Rated { video_id, status }) => {
                        self.desk.library.write().unwrap_or_else(|e| e.into_inner()).ratings.insert(video_id, status);
                    }
                    Ok(Edit::Offline | Edit::SignedOut) => {}
                    Ok(Edit::Lyrics { page, words }) => {
                        let tabs = self.desk.now().tabs;
                        let is_it = |tab: &Value| {
                            tab.pointer("/tabRenderer/endpoint/browseEndpoint/browseId").and_then(Value::as_str) == Some(&page)
                        };
                        if let Some(video_id) = tabs.video_id.clone().filter(|_| tabs.tabs.iter().any(is_it)) {
                            self.desk.library.write().unwrap_or_else(|e| e.into_inner()).lyrics = Some((video_id, words));
                        }
                    }
                    Ok(Edit::Profile) => {
                        {
                            let mut library = self.desk.library.write().unwrap_or_else(|e| e.into_inner());
                            library.ratings.clear();
                            library.lyrics = None;
                        }
                        self.reload_playlists().await;
                    }
                    Ok(Edit::Playlists | Edit::Copied) | Err(RecvError::Lagged(_)) => self.reload_playlists().await,
                    Err(RecvError::Closed) => return,
                },
            }
        }
    }
    async fn tell(&mut self, before: &mut Now) -> zbus::Result<()> {
        let now = self.desk.now();
        if !Arc::ptr_eq(&before.queue, &now.queue) {
            self.tell_tracks(before, &now).await?;
        }
        let had = self.player.told.get("Metadata").cloned();
        self.tracks.update().await?;
        self.player.update().await?;
        self.root.update().await?;
        self.playlists.update().await?;
        // The same song, but its length or rating is different
        if let Some(song) = now.song.as_ref().filter(|song| before.song.as_ref().is_some_and(|before| before.id == song.id))
            && had.as_ref() != self.player.told.get("Metadata")
        {
            let metadata = self.desk.metadata(song, now.status.duration).await;
            TrackList::track_metadata_changed(self.tracks.emitter(), track(song.id).into(), metadata).await?;
        }
        // Another song starts at 0 anyway
        if before.seeks != now.seeks {
            Player::seeked(self.player.emitter(), microseconds(now.position())).await?;
        }
        *before = now;
        Ok(())
    }
    async fn tell_tracks(&self, before: &Now, now: &Now) -> zbus::Result<()> {
        let emitter = self.tracks.emitter();
        let ids = |now: &Now| now.queue.items.iter().map(|item| item.id).collect::<Vec<_>>();
        let (old, new) = (ids(before), ids(now));
        if old == new {
            return Ok(());
        }
        let Some((removed, added)) = steps(&old, &new) else {
            let current = now.status.current.map_or(NO_TRACK, |id| track(id).into());
            return TrackList::track_list_replaced(emitter, new.into_iter().map(track).collect(), current).await;
        };
        for id in removed {
            TrackList::track_removed(emitter, track(id).into()).await?;
        }
        let list = self.tracks.interface.get().await;
        for at in added {
            let after = at.checked_sub(1).map_or(NO_TRACK, |at| track(new[at]).into());
            TrackList::track_added(emitter, list.row(&now.queue.items[at], now).await, after).await?;
        }
        Ok(())
    }
    async fn reload_playlists(&self) {
        let playlists = playlists(&self.desk.backend, &self.desk.covers).await;
        let before = {
            let mut library = self.desk.library.write().unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut library.playlists, playlists.clone())
        };
        for playlist in playlists {
            if before.iter().any(|old| old.path == playlist.path && *old != playlist) {
                // As above
                let _ = Playlists::playlist_changed(self.playlists.emitter(), playlist).await;
            }
        }
    }
}

/// Rows to take out, and places in `new` to fill in, in this order. None when it is simpler to start over.
fn steps(old: &[ItemId], new: &[ItemId]) -> Option<(Vec<ItemId>, Vec<usize>)> {
    let (was, is): (HashSet<_>, HashSet<_>) = (old.iter().collect(), new.iter().collect());
    let removed: Vec<_> = old.iter().filter(|id| !is.contains(id)).copied().collect();
    let added: Vec<_> = (0..new.len()).filter(|at| !was.contains(&new[*at])).collect();
    let in_order = old.iter().filter(|id| is.contains(id)).eq(new.iter().filter(|id| was.contains(id)));
    (in_order && removed.len() < old.len() && removed.len() + added.len() <= FEW).then_some((removed, added))
}

fn track(id: ItemId) -> OwnedObjectPath {
    path(format!("{TRACKS}{id}"))
}
fn row_of(path: &ObjectPath<'_>) -> Option<ItemId> {
    path.as_str().strip_prefix(TRACKS)?.parse().ok()
}
/// Paths take only letters, digits and `_`, so everything else is written as its number.
fn playlist_path(id: &str) -> OwnedObjectPath {
    let escape = |byte: u8| if byte.is_ascii_alphanumeric() { char::from(byte).to_string() } else { format!("_{byte:02x}") };
    path(format!("{PLAYLISTS}{}", id.bytes().map(escape).collect::<String>()))
}
fn playlist_of(path: &ObjectPath<'_>) -> Option<String> {
    let mut parts = path.as_str().strip_prefix(PLAYLISTS)?.split('_');
    let mut id = parts.next()?.as_bytes().to_vec();
    for part in parts {
        id.push(u8::from_str_radix(part.get(..2)?, 16).ok()?);
        id.extend(part[2..].bytes());
    }
    String::from_utf8(id).ok()
}
fn path(path: String) -> OwnedObjectPath {
    OwnedObjectPath::try_from(path).unwrap_or_else(|_| NO_TRACK.into())
}
fn microseconds(seconds: f64) -> i64 {
    (seconds * MICROSECONDS).round() as i64
}

/// The line under a song's title: artists, album and year, separated by dots.
#[derive(Debug, Default, PartialEq)]
struct Byline {
    artists: Vec<String>,
    album: Option<String>,
    year: Option<String>,
}
impl Byline {
    fn of(song: &Song) -> Self {
        let mut byline = Self::default();
        for run in song.data.pointer("/longBylineText/runs").and_then(Value::as_array).into_iter().flatten() {
            let text = run["text"].as_str().unwrap_or_default().trim();
            // Artists have the id of a channel
            match run.pointer("/navigationEndpoint/browseEndpoint/browseId").and_then(Value::as_str) {
                Some(id) if id.starts_with("MPRE") => byline.album = Some(text.into()),
                Some(id) if id.starts_with("UC") => byline.artists.push(text.into()),
                None if text.len() == 4 && text.bytes().all(|b| b.is_ascii_digit()) => byline.year = Some(text.into()),
                _ => {}
            }
        }
        // Not every artist has a page
        if byline.artists.is_empty() {
            byline.artists.extend(Some(song.text("shortBylineText")).filter(|name| !name.is_empty()));
        }
        byline
    }
}
fn rating_of(song: &Song) -> Option<LikeStatus> {
    let buttons = song.data.pointer("/menu/menuRenderer/topLevelButtons")?.as_array()?;
    LikeStatus::deserialize(buttons.iter().find_map(|button| button.pointer("/likeButtonRenderer/likeStatus"))?).ok()
}

/// Covers of a server that needs a login, which only this process has.
const OF_SERVER: &str = "/cover/";

/// An address that the rest of the desktop can open.
pub async fn cover(url: Option<&str>, backend: &Backend, folder: &Path) -> Option<String> {
    let url = url?;
    if url.starts_with(OF_SERVER) {
        return cover_of_server(url, backend, folder).await;
    }
    let Some(id) = url.strip_prefix("/img/").and_then(|file| file.strip_suffix(".svg")) else { return Some(url.into()) };
    let (id, folder) = (id.to_owned(), folder.to_owned());
    // Drawn the first time
    let file = tokio::task::spawn_blocking(move || cover_file(&id, &folder)).await.ok()?;
    file.inspect_err(|error| tracing::warn!("Cover for the desktop: {error}")).ok()
}

/// As a file, of which there is only one at a time.
async fn cover_of_server(url: &str, backend: &Backend, folder: &Path) -> Option<String> {
    const PREFIX: &str = "playing-";
    let name = format!(
        "{PREFIX}{:016x}",
        url.bytes().fold(0xcbf2_9ce4_8422_2325, |hash: u64, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
    );
    let file = std::path::absolute(folder.join(&name)).ok()?;
    if !file.exists() {
        let url = url::Url::parse("http://localhost").ok()?.join(url).ok()?;
        let mut parts = url.path_segments()?.skip(1);
        let (server, id) = (parts.next()?, url::form_urlencoded::parse(parts.next()?.as_bytes()).next()?.0);
        let cover = backend.session()?.cover(server, &id, COVER_SIZE).await?;
        for old in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            if old.file_name().to_string_lossy().starts_with(PREFIX) {
                // If it stays, the next one tries again
                let _ = std::fs::remove_file(old.path());
            }
        }
        write_atomically(&file, &cover.bytes).inspect_err(|error| tracing::warn!("Cover for the desktop: {error}")).ok()?;
    }
    url::Url::from_file_path(file).ok().map(Into::into)
}

/// The library's playlists, as the side bar lists them.
async fn playlists(backend: &Backend, covers: &Path) -> Vec<Playlist> {
    let mut playlists = vec![];
    let Some(session) = backend.unlocked() else { return playlists };
    for playlist in session.playlists().await {
        let largest = playlist.cover.pointer("/thumbnails").and_then(Value::as_array).and_then(|sizes| sizes.last()?.get("url")?.as_str());
        let icon = cover(largest.filter(|url| !url.starts_with(OF_SERVER)), backend, covers).await.unwrap_or_default();
        playlists.push(Playlist { path: playlist_path(&playlist.id), name: playlist.title, icon });
    }
    playlists
}

fn watch_of(url: &url::Url) -> Option<WatchEndpoint> {
    let host = url.host_str().unwrap_or_default();
    let page = url.path().trim_start_matches('/');
    let query = |name: &str| url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned());
    let (video_id, playlist_id) = match (host, page) {
        ("youtu.be", id) => (Some(id.to_owned()), query("list")),
        ("music.youtube.com" | "www.youtube.com" | "m.youtube.com" | "youtube.com", _) => match page {
            "watch" => (query("v"), query("list")),
            "playlist" => (None, query("list")),
            _ => return None,
        },
        _ => return None,
    };
    let is_id = |id: &String| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    let (video_id, playlist_id) = (video_id.filter(is_id), playlist_id.filter(is_id));
    (video_id.is_some() || playlist_id.is_some()).then(|| WatchEndpoint { video_id, playlist_id, ..WatchEndpoint::default() })
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader},
        process::{Child, Stdio},
        time::Duration,
    };

    use futures::StreamExt;
    use serde_json::json;
    use tempfile::TempDir;
    use tokio::time::timeout;
    use zbus::{MessageStream, message::Type as Kind, proxy::CacheProperties};

    use avocado_testkit::Catalog;

    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

    use super::*;
    use crate::{
        components::Components,
        instance::Paths,
        profiles::Profiles,
        protocol::{Pin, ProfileRequest},
        settings::Settings,
    };

    const PLAYLIST: &str = "PLinboxzero";
    const SONG: &str = "1hjkiss1nvf";
    /// One with lyrics.
    const SUNG: &str = "11rw0k3i5h9";
    const PATIENCE: Duration = Duration::from_secs(20);

    /// A silent player on a bus of its own, and a client that hears all its signals.
    struct Session {
        bus: Child,
        address: String,
        client: Connection,
        signals: MessageStream,
        player: Handle,
        backend: Arc<Backend>,
        profiles: Arc<Profiles>,
        _served: Connection,
        _home: TempDir,
    }
    impl Drop for Session {
        fn drop(&mut self) {
            let _ = self.bus.kill();
            let _ = self.bus.wait();
        }
    }
    impl Session {
        async fn start() -> Self {
            let daemon = std::process::Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address=1"])
                .stdout(Stdio::piped())
                .spawn();
            let mut bus = daemon.expect("this test needs dbus-daemon");
            let mut address = String::new();
            BufReader::new(bus.stdout.take().unwrap()).read_line(&mut address).unwrap();
            let address = address.trim().to_owned();

            let home = tempfile::tempdir().unwrap();
            let paths = Paths::inside(home.path());
            let backend = Arc::new(Backend::new(
                Components::open(paths.components(), None),
                Arc::new(crate::shelf::CacheFiles::new(paths.kept())),
                crate::package::Package::open(paths.updates()),
            ));
            let mut settings = Settings::default();
            settings.muted = true;
            let player = crate::player::Player::start(backend.clone(), settings).unwrap();
            let google = crate::profiles::Google::new(backend.components().clone(), None);
            let started = Profiles::start(paths.clone(), Arc::new(Catalog::new()), backend.clone(), player.clone(), None, google);
            let profiles = started.await.unwrap();
            let served =
                start(Builder::address(address.as_str()), player.clone(), backend.clone(), paths.cache.join("covers")).await.unwrap();
            let client = Builder::address(address.as_str()).build().await.unwrap();
            let rule = zbus::MatchRule::builder().msg_type(Kind::Signal).path(PATH).build().unwrap();
            let signals = MessageStream::for_match_rule(rule, &client, std::num::NonZero::new(1000)).await.unwrap();
            Self { bus, address, client, signals, player, backend, profiles, _served: served, _home: home }
        }
        async fn on(&self, interface: &str) -> zbus::Proxy<'static> {
            let builder = zbus::proxy::Builder::<zbus::Proxy<'_>>::new(&self.client);
            let builder = builder.destination(NAME).path(PATH).interface(format!("org.mpris.MediaPlayer2{interface}"));
            builder.cache_properties(CacheProperties::No).build().await.unwrap()
        }
        /// The next signal of this name, read as `T`.
        async fn heard<T: serde::de::DeserializeOwned + Type>(&mut self, name: &str) -> T {
            let wait = async {
                loop {
                    let signal = self.signals.next().await.unwrap().unwrap();
                    if signal.header().member().is_some_and(|member| member.as_str() == name) {
                        return signal.body().deserialize().unwrap();
                    }
                }
            };
            timeout(PATIENCE, wait).await.unwrap_or_else(|_| panic!("no {name}"))
        }
        /// Until this property is told to be this.
        async fn told(&mut self, property: &str, value: impl Into<Variant<'static>>) {
            let value = value.into();
            loop {
                let (_, changed, _): (String, HashMap<String, OwnedVariant>, Vec<String>) = self.heard("PropertiesChanged").await;
                if changed.get(property).is_some_and(|now| **now == value) {
                    return;
                }
            }
        }
        /// Paused at the start of a playlist.
        async fn load(&mut self) {
            let playlist = WatchEndpoint { playlist_id: Some(PLAYLIST.into()), ..WatchEndpoint::default() };
            self.player.obey(Command::Load(playlist)).await;
            let _: (Vec<OwnedObjectPath>, OwnedObjectPath) = self.heard("TrackListReplaced").await;
            self.player.obey(Command::Pause).await;
            self.told("PlaybackStatus", "Paused").await;
        }
    }
    type Answer = HashMap<String, OwnedVariant>;
    fn text(metadata: &Answer, name: &str) -> String {
        String::try_from(metadata[name].clone()).unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn describes_the_app_and_its_songs() {
        let mut session = Session::start().await;
        let (root, player) = (session.on("").await, session.on(".Player").await);
        assert_eq!(root.get_property::<String>("Identity").await.unwrap(), "Avocado");
        assert!(root.get_property::<bool>("HasTrackList").await.unwrap());
        assert_eq!(root.get_property::<Vec<String>>("SupportedUriSchemes").await.unwrap(), ["https", "http"]);
        assert_eq!(player.get_property::<String>("PlaybackStatus").await.unwrap(), "Stopped");
        assert!(player.get_property::<Answer>("Metadata").await.unwrap().is_empty());
        assert!(!player.get_property::<bool>("CanPlay").await.unwrap());

        session.load().await;
        let song = session.player.now().borrow().song.clone().unwrap();
        let metadata: Answer = player.get_property("Metadata").await.unwrap();
        assert_eq!(ObjectPath::try_from(&*metadata["mpris:trackid"]).unwrap(), *track(song.id));
        assert_eq!(text(&metadata, "xesam:title"), song.text("title"));
        assert_eq!(text(&metadata, "xesam:url"), format!("https://avocado.test/watch?v={}", song.video_id));
        assert!(text(&metadata, "mpris:artUrl").starts_with("file:///") && !text(&metadata, "xesam:album").is_empty());
        assert_eq!(text(&metadata, "xesam:contentCreated").len(), 4);
        assert_eq!(Vec::<String>::try_from(metadata["xesam:artist"].clone()).unwrap(), [song.text("shortBylineText")]);
        assert!(i64::try_from(&*metadata["mpris:length"]).unwrap() > 1_000_000);
        assert!(player.get_property::<bool>("CanPlay").await.unwrap());

        let like = json!({ "target": { "videoId": song.video_id } });
        session.backend.post("like/like", like.as_object().unwrap().clone()).await;
        let (id, metadata): (OwnedObjectPath, Answer) = session.heard("TrackMetadataChanged").await;
        assert_eq!((id, f64::try_from(&*metadata["xesam:userRating"]).unwrap()), (track(song.id), 1.));

        // Lyrics are there once somebody opened them
        session.player.obey(Command::Load(WatchEndpoint { video_id: Some(SUNG.into()), ..WatchEndpoint::default() })).await;
        let mut now = session.player.now();
        let is_loaded =
            |now: &Now| now.tabs.video_id.as_deref() == Some(SUNG) && now.song.as_ref().is_some_and(|song| song.video_id == SUNG);
        let song = now.wait_for(is_loaded).await.unwrap().song.clone().unwrap();
        assert!(!player.get_property::<Answer>("Metadata").await.unwrap().contains_key("xesam:asText"));
        let page = json!({ "browseId": format!("MPLYt_{SUNG}") });
        session.backend.post("browse", page.as_object().unwrap().clone()).await;
        let (id, metadata) = loop {
            // Its length may be news as well
            let (id, metadata): (OwnedObjectPath, Answer) = session.heard("TrackMetadataChanged").await;
            if metadata.contains_key("xesam:asText") {
                break (id, metadata);
            }
        };
        assert_eq!(id, track(song.id));
        assert!(text(&metadata, "xesam:asText").lines().count() > 3);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn controls_playback() {
        let mut session = Session::start().await;
        let player = session.on(".Player").await;
        session.load().await;
        let now = session.player.now();
        let first = now.borrow().status.current.unwrap();

        // Answered only once it happened
        player.call::<_, _, ()>("Seek", &5_000_000i64).await.unwrap();
        assert_eq!(player.get_property::<i64>("Position").await.unwrap(), 5_000_000);
        assert_eq!(session.heard::<i64>("Seeked").await, 5_000_000);
        player.call::<_, _, ()>("SetPosition", &(track(first), 9_000_000i64)).await.unwrap();
        assert_eq!(session.heard::<i64>("Seeked").await, 9_000_000);
        for stale in [(track(first + 1), 1i64), (track(first), -1), (track(first), i64::MAX)] {
            player.call::<_, _, ()>("SetPosition", &stale).await.unwrap();
        }
        assert_eq!(player.get_property::<i64>("Position").await.unwrap(), 9_000_000);

        // A paused player stays paused
        player.call::<_, _, ()>("Next", &()).await.unwrap();
        let second = now.borrow().status.current.unwrap();
        assert_ne!(first, second);
        assert_eq!(player.get_property::<String>("PlaybackStatus").await.unwrap(), "Paused");
        player.call::<_, _, ()>("Previous", &()).await.unwrap();
        assert_eq!(now.borrow().status.current, Some(first));
        player.call::<_, _, ()>("Seek", &i64::MAX).await.unwrap();
        assert_eq!(now.borrow().status.current, Some(second), "past the end is the next song");

        player.set_property("LoopStatus", "Track").await.unwrap();
        session.told("LoopStatus", "Track").await;
        assert!(player.set_property("LoopStatus", "Sometimes").await.is_err());
        player.set_property("Rate", 1.5).await.unwrap();
        session.told("Rate", 1.5).await;
        player.set_property("Rate", 100.).await.unwrap();
        assert_eq!(player.get_property::<f64>("Rate").await.unwrap(), 2.);
        player.set_property("Volume", -1.).await.unwrap();
        assert_eq!(player.get_property::<f64>("Volume").await.unwrap(), 0.);
        player.set_property("Shuffle", true).await.unwrap();
        session.told("Shuffle", true).await;
        assert_eq!(now.borrow().status.current, Some(second));

        player.call::<_, _, ()>("Stop", &()).await.unwrap();
        assert_eq!(player.get_property::<String>("PlaybackStatus").await.unwrap(), "Stopped");

        assert!(player.call::<_, _, ()>("OpenUri", &"https://example.com/watch?v=1").await.is_err());
        player.call::<_, _, ()>("OpenUri", &format!("https://music.youtube.com/watch?v={SONG}")).await.unwrap();
        let mut now = session.player.now();
        let opened = now.wait_for(|now| now.song.as_ref().is_some_and(|song| song.video_id == SONG));
        assert!(timeout(PATIENCE, opened).await.is_ok());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn edits_the_track_list() {
        let mut session = Session::start().await;
        let list = session.on(".TrackList").await;
        session.load().await;
        let tracks: Vec<OwnedObjectPath> = list.get_property("Tracks").await.unwrap();
        assert!(tracks.len() > 3);
        let asked = vec![tracks[2].clone(), tracks[0].clone(), path("/not/a/track".into())];
        let metadata: Vec<Answer> = list.call("GetTracksMetadata", &(asked,)).await.unwrap();
        let ids: Vec<_> = metadata.iter().map(|data| ObjectPath::try_from(&*data["mpris:trackid"]).unwrap()).collect();
        assert_eq!(ids, [(*tracks[2]).clone(), (*tracks[0]).clone()]);

        let uri = format!("https://music.youtube.com/watch?v={SONG}");
        for after in [tracks[1].clone(), NO_TRACK.into()] {
            list.call::<_, _, ()>("AddTrack", &(&uri, &after, false)).await.unwrap();
            let (added, told): (Answer, OwnedObjectPath) = session.heard("TrackAdded").await;
            assert_eq!((text(&added, "xesam:url"), told), (format!("https://avocado.test/watch?v={SONG}"), after));
        }
        let now: Vec<OwnedObjectPath> = list.get_property("Tracks").await.unwrap();
        assert_eq!((now.len(), &now[1], &now[2]), (tracks.len() + 2, &tracks[0], &tracks[1]));

        list.call::<_, _, ()>("RemoveTrack", &now[0]).await.unwrap();
        assert_eq!(session.heard::<OwnedObjectPath>("TrackRemoved").await, now[0]);
        list.call::<_, _, ()>("GoTo", &tracks[2]).await.unwrap();
        assert_eq!(session.player.now().borrow().status.current, row_of(&tracks[2]));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn lists_and_plays_playlists() {
        let mut session = Session::start().await;
        let playlists = session.on(".Playlists").await;
        let count: u32 = playlists.get_property("PlaylistCount").await.unwrap();
        let all: Vec<Playlist> = playlists.call("GetPlaylists", &(0u32, 100u32, "User", false)).await.unwrap();
        assert!(count > 0, "{all:?}");
        assert!(all.len() == count as usize && all.iter().all(|playlist| playlist.icon.starts_with("file:///")));
        let last: Vec<Playlist> = playlists.call("GetPlaylists", &(0u32, 1u32, "Alphabetical", true)).await.unwrap();
        assert_eq!(last[0].name.to_lowercase(), all.iter().map(|playlist| playlist.name.to_lowercase()).max().unwrap());
        assert!(!playlists.get_property::<MaybePlaylist>("ActivePlaylist").await.unwrap().valid);

        // One that somebody else made joins the library with a like
        let like = json!({ "target": { "playlistId": PLAYLIST } });
        session.backend.post("like/like", like.as_object().unwrap().clone()).await;
        session.told("PlaylistCount", count + 1).await;
        assert!(playlists.call::<_, _, ()>("ActivatePlaylist", &playlist_path("nope")).await.is_err());
        playlists.call::<_, _, ()>("ActivatePlaylist", &playlist_path(PLAYLIST)).await.unwrap();
        session.heard::<(Vec<OwnedObjectPath>, OwnedObjectPath)>("TrackListReplaced").await;
        let active: MaybePlaylist = playlists.get_property("ActivePlaylist").await.unwrap();
        assert!(active.valid && active.playlist.path == playlist_path(PLAYLIST));

        session.backend.post("playlist/create", json!({ "title": "Night bus" }).as_object().unwrap().clone()).await;
        session.told("PlaylistCount", count + 2).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_second_player_takes_another_name() {
        let session = Session::start().await;
        let covers = session._home.path().join("covers");
        let names = fdo::DBusProxy::new(&session.client).await.unwrap();
        let _other =
            start(Builder::address(session.address.as_str()), session.player.clone(), session.backend.clone(), covers).await.unwrap();
        let name = format!("{NAME}.instance{}", std::process::id());
        assert!(names.name_has_owner(name.as_str().try_into().unwrap()).await.unwrap());
    }

    #[test]
    fn paths_and_steps() {
        for id in ["PLa-b_c", "RD", "LM", "é"] {
            assert_eq!(playlist_of(&playlist_path(id)).as_deref(), Some(id));
        }
        assert_eq!(steps(&[1, 2, 3], &[1, 9, 3, 8]), Some((vec![2], vec![1, 3])));
        assert_eq!(steps(&[1, 2, 3], &[3, 2, 1]), None, "another order");
        assert_eq!(steps(&[1, 2], &[3, 4]), None, "nothing is left");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_locked_profile_shows_only_its_song() {
        let mut session = Session::start().await;
        let (list, playlists, player) = (session.on(".TrackList").await, session.on(".Playlists").await, session.on(".Player").await);
        session.load().await;
        let pin = Some(Pin("2580".into()));
        session.profiles.obey(ProfileRequest::SetPin { old: None, new: pin }).await.unwrap();
        session.profiles.obey(ProfileRequest::Lock).await.unwrap();
        session.told("PlaylistCount", 0u32).await;
        assert!(list.get_property::<Vec<OwnedObjectPath>>("Tracks").await.unwrap().is_empty());
        assert!(player.get_property::<Answer>("Metadata").await.unwrap().contains_key("xesam:title"));
        player.call::<_, _, ()>("Next", &()).await.unwrap();
        session.profiles.obey(ProfileRequest::Unlock(Pin("2580".into()))).await.unwrap();
        session.told("PlaylistCount", 1u32).await;
        assert!(list.get_property::<Vec<OwnedObjectPath>>("Tracks").await.unwrap().len() > 3);
        assert_eq!(playlists.get_property::<u32>("PlaylistCount").await.unwrap(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_profile_is_locked_together_with_the_screen() {
        let mut session = Session::start().await;
        let bus = Builder::address(session.address.as_str()).build().await.unwrap();
        crate::desktop::screen::follow(bus, session.profiles.clone());
        let pin = Some(Pin("2580".into()));
        session.profiles.obey(ProfileRequest::SetPin { old: None, new: pin }).await.unwrap();
        // It may not listen yet
        while session.profiles.state().borrow().cover.is_none() {
            let interface = "org.freedesktop.ScreenSaver";
            session.client.emit_signal(None::<&str>, "/ScreenSaver", interface, "ActiveChanged", &true).await.unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        session.told("PlaylistCount", 0u32).await;
    }

    #[test]
    fn links() {
        let watch = |uri: &str| watch_of(&url::Url::parse(uri).unwrap()).map(|watch| (watch.video_id, watch.playlist_id));
        let some = |id: &str| Some(id.to_owned());
        assert_eq!(watch("https://music.youtube.com/watch?v=abc&list=PL-1&si=x"), Some((some("abc"), some("PL-1"))));
        assert_eq!(watch("https://music.youtube.com/playlist?list=PL1"), Some((None, some("PL1"))));
        assert_eq!(watch("https://youtu.be/abc?t=3"), Some((some("abc"), None)));
        for other in ["https://example.com/watch?v=abc", "https://music.youtube.com/", "https://youtube.com/watch?v=a%20b"] {
            assert_eq!(watch(other), None);
        }
    }

    #[test]
    fn bylines() {
        let song = |runs: Value| Song {
            id: 1,
            video_id: "a".into(),
            data: Arc::new(json!({
                "longBylineText": { "runs": runs }, "shortBylineText": { "runs": [{ "text": "Nobody" }] },
            })),
        };
        let link = |text: &str, id: &str| json!({ "text": text, "navigationEndpoint": { "browseEndpoint": { "browseId": id } } });
        let dot = json!({ "text": " • " });
        let all = song(json!([link("A", "UC1"), { "text": " & " }, link("B", "UC2"), dot, link("C", "MPREb_1"), dot, { "text": "1999" }]));
        let expected = Byline { artists: vec!["A".into(), "B".into()], album: Some("C".into()), year: Some("1999".into()) };
        assert_eq!(Byline::of(&all), expected);
        assert_eq!(Byline::of(&song(json!([{ "text": "Nobody" }, dot, { "text": "2.6B views" }]))).artists, ["Nobody"]);
    }

    /// Stands in for the desktop's notifications. Says which one was closed before each.
    struct Shown(tokio::sync::mpsc::UnboundedSender<(u32, String, String, HashMap<String, OwnedVariant>)>, AtomicU32);
    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl Shown {
        #[expect(clippy::too_many_arguments, reason = "the specification has them")]
        fn notify(
            &self,
            _app_name: String,
            replaces: u32,
            _icon: String,
            title: String,
            body: String,
            _actions: Vec<String>,
            hints: HashMap<String, OwnedVariant>,
            _timeout: i32,
        ) -> u32 {
            assert_eq!(replaces, 0);
            self.0.send((self.1.swap(0, SeqCst), title, body, hints)).unwrap();
            7
        }
        fn close_notification(&self, id: u32) {
            self.1.store(id, SeqCst);
        }
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn tells_about_songs_only_when_asked_to() {
        let session = Session::start().await;
        let (shown, mut notifications) = tokio::sync::mpsc::unbounded_channel();
        let desktop = Builder::address(session.address.as_str()).name("org.freedesktop.Notifications");
        let _desktop = desktop.serve_at("/org/freedesktop/Notifications", Shown(shown, AtomicU32::new(0))).build().await.unwrap();
        let covers = session._home.path().join("covers");
        tokio::spawn(super::super::notify::run(session._served.clone(), session.player.now(), session.backend.clone(), covers));
        let mut now = session.player.now();
        let mut hear = async |command| {
            let before = now.borrow().status.current;
            session.player.obey(command).await;
            let heard = |now: &Now| now.status.current != before && now.status.playing && !now.status.buffering;
            timeout(PATIENCE, now.wait_for(heard)).await.expect("sound").unwrap().song.clone().unwrap()
        };

        hear(Command::Load(WatchEndpoint { playlist_id: Some(PLAYLIST.into()), ..WatchEndpoint::default() })).await;
        session.player.obey(Command::Prefer(crate::protocol::Preference::Notify(true))).await;
        for last in [0, 7] {
            let song = hear(Command::Next).await;
            let (closed, title, body, hints) = timeout(PATIENCE, notifications.recv()).await.expect("a notification").unwrap();
            // Nothing came for the first song, nor twice for this one
            assert_eq!((closed, title), (last, song.text("title")));
            assert!(!body.is_empty());
            assert!(String::try_from(hints["image-path"].clone()).unwrap().starts_with("file:"));
        }
    }
}
