//! Owns the queue and the sound. Everything reaches it as a message, so nothing in here can happen at the same time as something else.
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use avocado_innertube::{
    LikeTarget, WatchEndpoint,
    server::{Body, Video},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{
    Notify,
    broadcast::{self, error::RecvError},
    mpsc, oneshot, watch,
};

use crate::{
    audio::{self, Load, LoadId, Output},
    backend::{Backend, Edit},
    protocol::{Command, Event, ItemId, LONGEST_CROSSFADE, Preference, Preferences, Repeat, SPEEDS, Shape, Status, Tabs},
    queue::{More, Page, Queue, Song},
    session::{Audio, Session},
    settings::{Choices, Settings},
    store::{Store, now},
};

/// Songs in a row that wouldn't play before giving up, so a queue of them doesn't race to its end.
const MAX_FAILURES: u32 = 3;
/// How often the position is told. Windows count in between; the media controls of the desktop do not.
const RESYNC: Duration = Duration::from_secs(1);
/// Seconds into a song when the next one is fetched. Not sooner, for those who skip through a list.
const SETTLED: f64 = 5.;
/// How often the place in the song is written down while it plays, in case this process has no time to say goodbye.
const KEEP: Duration = Duration::from_secs(30);
/// Its name in the profile.
pub const QUEUE: &str = "queue";
/// A song counts as played after half of it, or after this many seconds.
const LONG_ENOUGH: f64 = 240.;

pub enum Message {
    Command(Command),
    /// The same, for who wants to know when it was done.
    Obey(Command, oneshot::Sender<()>),
    /// Another profile, or none that can be played from.
    Session(Option<Arc<Session>>, oneshot::Sender<()>),
    Locked(bool, oneshot::Sender<()>),
    /// An answer to what was asked in the session of this number.
    Of(u64, Box<Message>),
    /// No window is left.
    NoWindow,
    Audio(LoadId, audio::Event),
    Loaded {
        request: u64,
        wanted: Option<String>,
        result: Answer,
    },
    Retuned {
        request: u64,
        result: Answer,
    },
    Extended {
        request: u64,
        by_automix: bool,
        result: Answer,
    },
    Added {
        place: Place,
        result: Answer,
    },
    Tabs {
        video_id: String,
        result: Answer,
    },
    Opened {
        opening: LoadId,
        result: Result<Audio, String>,
    },
}
type Answer = Result<Value, String>;
#[derive(Clone, Copy)]
pub enum Place {
    Next,
    Last,
    After { row: Option<ItemId>, play: bool },
}

/// What the rest of the process sees of the player.
#[derive(Clone)]
pub struct Handle {
    messages: mpsc::UnboundedSender<Message>,
    events: broadcast::Sender<Event>,
    now: watch::Receiver<Now>,
    window_closed: Arc<Notify>,
}
/// Everything a newly connected window has to know, and all that the desktop shows.
#[derive(Debug, Clone)]
pub struct Now {
    pub status: Status,
    pub queue: Arc<crate::protocol::QueueState>,
    pub tabs: Arc<Tabs>,
    pub song: Option<Song>,
    /// When `status` was true.
    pub at: Instant,
    /// Counts jumps to another position in the song.
    pub seeks: u64,
    /// None without a window.
    pub fullscreen: Option<bool>,
    pub preferences: Preferences,
    /// Only the current song may be shown.
    pub locked: bool,
}
impl Default for Now {
    fn default() -> Self {
        let (status, queue, tabs) = Default::default();
        let preferences = Preferences::default();
        Self { status, queue, tabs, song: None, at: Instant::now(), seeks: 0, fullscreen: None, preferences, locked: false }
    }
}
impl Now {
    /// Seconds into the song, at this moment.
    pub fn position(&self) -> f64 {
        self.status.position_after(self.at.elapsed())
    }
}
impl Handle {
    pub fn send(&self, command: Command) {
        // Fails only while shutting down
        let _ = self.messages.send(Message::Command(command));
    }
    /// Waits until it was carried out. What had to be asked for may still be on its way.
    pub async fn obey(&self, command: Command) {
        let (done, wait) = oneshot::channel();
        let _ = self.messages.send(Message::Obey(command, done));
        let _ = wait.await;
    }
    /// Pauses, writes the queue down, and goes on with that of another profile.
    pub async fn change_session(&self, session: Option<Arc<Session>>) {
        let (done, wait) = oneshot::channel();
        let _ = self.messages.send(Message::Session(session, done));
        let _ = wait.await;
    }
    pub async fn set_locked(&self, locked: bool) {
        let (done, wait) = oneshot::channel();
        let _ = self.messages.send(Message::Locked(locked, done));
        let _ = wait.await;
    }
    /// Says something that the player has nothing to do with.
    pub fn tell(&self, event: Event) {
        // Fails when no window is open
        let _ = self.events.send(event);
    }
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }
    pub fn now(&self) -> watch::Receiver<Now> {
        self.now.clone()
    }
    pub fn window_closed(&self, was_last: bool) {
        if was_last {
            let _ = self.messages.send(Message::NoWindow);
        }
        self.window_closed.notify_one();
    }
    pub async fn on_window_closed(&self) {
        self.window_closed.notified().await;
    }
}

pub struct Player {
    backend: Arc<Backend>,
    session: Option<Arc<Session>>,
    /// Counts them.
    sessions: u64,
    locked: bool,
    settings: Settings,
    choices: Choices,
    output: Output,
    queue: Queue,
    messages: mpsc::UnboundedSender<Message>,
    events: broadcast::Sender<Event>,
    now: watch::Sender<Now>,

    playing: bool,
    stopped: bool,
    speed: f64,
    loading: bool,
    buffering: bool,
    /// The current song is in the output.
    loaded: bool,
    /// Until it is, the one before it goes on, and then fades out.
    fading: bool,
    seconds: Option<f64>,
    loudness_db: f64,
    video: Option<Shape>,
    /// Where to start once loaded.
    start_at: f64,
    tabs: Arc<Tabs>,
    failures: u32,
    extending: bool,
    /// Each tells late answers from current ones.
    request: u64,
    opening: LoadId,
    /// The song that was fetched ahead of its turn.
    prepared: Option<String>,
    /// How much of the current song was heard, in its seconds. None once it counted as played.
    heard: Option<f64>,
    /// When the queue was last written down.
    kept: Instant,
}

/// What is written down of the queue.
#[derive(Default, Serialize, Deserialize)]
struct Kept<Q> {
    position: f64,
    queue: Q,
}

impl Player {
    pub fn start(backend: Arc<Backend>, settings: Settings) -> std::io::Result<Handle> {
        let (messages, mut received) = mpsc::unbounded_channel();
        let (events, _) = broadcast::channel(256);
        let (now, watch) = watch::channel(Now::default());
        let to_self = messages.clone();
        let output = Output::new(move |id, event| {
            let _ = to_self.send(Message::Audio(id, event));
        })?;
        let handle = Handle { messages: messages.clone(), events: events.clone(), now: watch, window_closed: Arc::default() };
        let mut player = Self {
            backend,
            session: None,
            sessions: 0,
            locked: false,
            settings,
            choices: Choices::default(),
            output,
            queue: Queue::default(),
            messages,
            events,
            now,
            playing: false,
            stopped: true,
            speed: 1.,
            loading: false,
            buffering: false,
            loaded: false,
            fading: false,
            seconds: None,
            loudness_db: 0.,
            video: None,
            start_at: 0.,
            tabs: Arc::default(),
            failures: 0,
            extending: false,
            request: 0,
            opening: 0,
            prepared: None,
            heard: Some(0.),
            kept: Instant::now(),
        };
        player.apply_volume();
        player.apply_choices();
        tokio::spawn({
            let (events, mut components) = (player.events.clone(), player.backend.components().state());
            async move {
                while components.changed().await.is_ok() {
                    let state = components.borrow_and_update().clone();
                    // Fails without a window
                    let _ = events.send(Event::Components(state));
                }
            }
        });
        tokio::spawn({
            let (events, mut package) = (player.events.clone(), player.backend.package().state());
            async move {
                while package.changed().await.is_ok() {
                    let state = package.borrow_and_update().clone();
                    let _ = events.send(Event::Package(state));
                }
            }
        });
        player.backend.tasks().start();
        tokio::spawn({
            let (events, mut tasks) = (player.events.clone(), player.backend.tasks().state());
            async move {
                while tasks.changed().await.is_ok() {
                    let state = tasks.borrow_and_update().clone();
                    let _ = events.send(Event::Tasks(state));
                }
            }
        });
        tokio::spawn({
            let (events, mut edits) = (player.events.clone(), player.backend.edits());
            async move {
                loop {
                    match edits.recv().await {
                        Ok(Edit::Offline) => {
                            let _ = events.send(Event::Toast("You’re offline. This page may be out of date.".into()));
                        }
                        Ok(Edit::SignedOut) => {
                            let _ = events.send(Event::Toast("Google ended your sign-in. Sign in again in Settings → Profiles.".into()));
                        }
                        Ok(Edit::Copied) => {
                            let _ = events.send(Event::Library);
                        }
                        Ok(_) | Err(RecvError::Lagged(_)) => {}
                        Err(RecvError::Closed) => return,
                    }
                }
            }
        });
        tokio::spawn(async move {
            let mut resync = tokio::time::interval(RESYNC);
            loop {
                tokio::select! {
                    message = received.recv() => match message {
                        Some(message) => player.handle(message),
                        None => return,
                    },
                    _ = resync.tick(), if player.playing => {
                        player.publish();
                        player.prepare_next();
                        player.count();
                        if player.kept.elapsed() > KEEP {
                            player.keep();
                        }
                    }
                }
            }
        });
        Ok(handle)
    }

    fn handle(&mut self, message: Message) {
        match message {
            Message::Command(command) => self.obey(command),
            Message::Obey(command, done) => {
                self.obey(command);
                // Fails when nobody waits any more
                let _ = done.send(());
            }
            Message::Session(session, done) => {
                self.change_session(session);
                let _ = done.send(());
            }
            Message::Locked(locked, done) => {
                self.locked = locked;
                self.now.send_modify(|now| now.locked = locked);
                let _ = done.send(());
            }
            Message::Of(session, message) if session == self.sessions => self.handle(*message),
            Message::NoWindow => {
                self.set_fullscreen(None);
                self.keep();
            }
            Message::Audio(id, event) if id == self.opening && self.loaded => self.hear(event),
            Message::Opened { opening, result } if opening == self.opening => match result {
                Ok(audio) => self.play_audio(audio),
                Err(reason) => self.failed(reason),
            },
            Message::Loaded { request, wanted, result } if request == self.request => self.loaded(wanted.as_deref(), result),
            Message::Retuned { request, result } if request == self.request => match result {
                Ok(response) => {
                    self.queue.retune(Page::read(&response));
                    self.queue_changed();
                }
                Err(error) => self.toast(error),
            },
            Message::Extended { request, by_automix, result } => {
                self.extending = false;
                if request == self.request {
                    match result {
                        Ok(response) if by_automix => self.queue.extend(Page::read(&response)),
                        Ok(response) => self.queue.extend(Page::read_more(&response)),
                        Err(_) => self.queue.end_here(),
                    }
                    self.queue_changed();
                }
            }
            Message::Added { place, result } => self.added(place, result),
            Message::Tabs { video_id, result } => self.got_tabs(&video_id, result),
            // About something that was replaced meanwhile
            Message::Of(..) | Message::Audio(..) | Message::Opened { .. } | Message::Loaded { .. } | Message::Retuned { .. } => {}
        }
    }

    fn obey(&mut self, command: Command) {
        if self.locked && !is_harmless(&command) {
            return;
        }
        match command {
            Command::Load(endpoint) => {
                self.request += 1;
                self.loading = true;
                let (request, wanted) = (self.request, endpoint.video_id.clone());
                self.ask("next", watch_body(&endpoint), move |result| Message::Loaded { request, wanted, result });
            }
            Command::Retune(endpoint) if self.queue.current().is_some() => {
                self.request += 1;
                let request = self.request;
                self.ask("next", watch_body(&endpoint), move |result| Message::Retuned { request, result });
            }
            Command::Add { target, next } => {
                let place = if next { Place::Next } else { Place::Last };
                self.ask("music/get_queue", queue_body(&target), move |result| Message::Added { place, result });
            }
            Command::Insert { target, after, play } => {
                let place = Place::After { row: after, play };
                self.ask("music/get_queue", queue_body(&target), move |result| Message::Added { place, result });
            }
            Command::Remove(id) => self.remove(id),
            Command::Move { item, to } => {
                self.queue.move_to(item, to);
                self.queue_changed();
            }
            Command::Jump(id) if self.queue.jump(id) => self.begin(true),
            Command::Toggle => self.set_playing(!self.playing),
            Command::Play => self.set_playing(true),
            Command::Pause => self.set_playing(false),
            Command::Stop => self.stop(),
            Command::Next if self.queue.next() => self.begin(true),
            Command::SkipNext if self.queue.next() => self.begin(self.playing),
            // Like most players: restarts the song unless it has only just begun
            Command::Previous | Command::SkipPrevious if self.position() > 3. || !self.queue.previous() => self.seek(0.),
            Command::Previous => self.begin(true),
            Command::SkipPrevious => self.begin(self.playing),
            Command::Seek(seconds) => self.seek(seconds),
            Command::SeekBy(seconds) => self.seek(self.position() + seconds),
            Command::SetShuffle(on) => {
                self.queue.set_shuffled(on);
                self.queue_changed();
            }
            Command::SetRepeat(repeat) => self.queue.repeat = repeat,
            Command::CycleRepeat => self.queue.cycle_repeat(),
            Command::SetSpeed(speed) if speed.is_finite() => {
                let speed = speed.clamp(SPEEDS[0], SPEEDS[SPEEDS.len() - 1]);
                if speed != self.speed {
                    self.speed = speed;
                    self.output.set_speed(speed);
                }
            }
            Command::SetAutoplay(on) => {
                self.choices.autoplay = on;
                self.save_choices();
                self.extend(false);
            }
            Command::SetVolume { volume, muted } if volume.is_finite() => {
                self.settings.volume = volume.clamp(0., 100.);
                self.settings.muted = muted;
                self.settings.save();
                self.apply_volume();
            }
            Command::LoadMore => self.extend(true),
            Command::RefreshTabs => self.refresh_tabs(),
            Command::Components(command) => self.backend.components().obey(command),
            Command::Package(command) => self.backend.package().obey(command),
            Command::Task(command) => self.backend.tasks().obey(command),
            Command::Prefer(preference) => self.prefer(preference),
            // For the rest of the process
            Command::Show { token } => self.emit(Event::Show { token }),
            Command::SetFullscreen(on) => self.emit(Event::Fullscreen(on)),
            Command::WindowIsFullscreen(on) => self.set_fullscreen(Some(on)),
            Command::Quit => {
                self.keep();
                self.emit(Event::Quit);
            }
            Command::Retune(_)
            | Command::Jump(_)
            | Command::Next
            | Command::SkipNext
            | Command::SetVolume { .. }
            | Command::SetSpeed(_) => {}
        }
        self.publish();
    }

    fn prefer(&mut self, preference: Preference) {
        let chosen = &mut self.choices.preferences;
        match preference {
            Preference::Resume(on) => chosen.resume = on,
            Preference::KeepPlaying(on) => {
                self.settings.keep_playing = on;
                self.settings.save();
            }
            Preference::CacheLimit(megabytes) => {
                self.settings.cache_limit = megabytes;
                self.settings.save();
                self.backend.files().set_limit(megabytes);
            }
            Preference::Notify(on) => chosen.notify = on,
            Preference::EvenLoudness(on) => chosen.even_loudness = on,
            Preference::Crossfade(seconds) => chosen.crossfade = seconds.min(LONGEST_CROSSFADE),
            Preference::Video(on) => chosen.video = on,
            Preference::Start(page) => chosen.start = page,
            Preference::Scrobble(on) => chosen.scrobble = on,
            Preference::DislikesAsStar(on) => chosen.dislikes_as_star = on,
        }
        self.save_choices();
        if let Preference::DislikesAsStar(on) = preference {
            self.backend.tasks().rate_dislikes(on);
        }
        self.apply_choices();
        self.output.set_level(self.level());
        self.keep();
    }
    fn apply_choices(&self) {
        let Settings { keep_playing, cache_limit, .. } = self.settings;
        let chosen = Preferences { keep_playing, cache_limit, ..self.choices.preferences };
        self.now.send_modify(|now| now.preferences = chosen);
        self.emit(Event::Preferences(chosen));
        self.apply_crossfade();
    }
    fn save_choices(&self) {
        if let Some(store) = self.store() {
            self.choices.save(store);
        }
    }

    // Profiles

    fn store(&self) -> Option<&Store> {
        self.session.as_ref().map(|session| &**session.store())
    }
    fn change_session(&mut self, session: Option<Arc<Session>>) {
        self.keep();
        self.stop();
        // Whatever is on its way belongs to the one before
        self.sessions += 1;
        self.request += 1;
        (self.loading, self.extending, self.failures, self.locked) = (false, false, 0, false);
        (self.queue, self.prepared, self.speed) = (Queue::default(), None, 1.);
        self.output.set_speed(1.);
        self.session = session.clone();
        self.choices = self.store().map(Choices::load).unwrap_or_default();
        self.backend.set_session(session);
        self.now.send_modify(|now| now.locked = false);
        self.restore();
        self.apply_choices();
        self.set_tabs(Tabs::default());
        self.queue_changed();
    }

    // Over a restart

    /// Writes the queue down, or forgets it if that isn't wanted.
    fn keep(&mut self) {
        self.kept = Instant::now();
        let Some(store) = self.store() else { return };
        if !self.choices.preferences.resume || self.queue.current().is_none() {
            return store.keep(QUEUE, None);
        }
        let json = serde_json::to_vec(&Kept { position: self.position(), queue: &self.queue }).unwrap_or_default();
        store.keep(QUEUE, Some(&json));
    }
    /// Paused, where it was left.
    fn restore(&mut self) {
        if !self.choices.preferences.resume {
            return;
        }
        let Some(json) = self.store().and_then(|store| store.kept(QUEUE)) else { return };
        match serde_json::from_slice::<Kept<Queue>>(&json) {
            Ok(Kept { position, queue }) if queue.is_sound() && position.is_finite() => {
                (self.queue, self.start_at, self.stopped) = (queue, position.max(0.), false);
            }
            Ok(_) => tracing::warn!("The queue that was kept is damaged"),
            Err(error) => tracing::warn!("The queue that was kept is unreadable: {error}"),
        }
    }

    // Asking and telling

    fn ask(&self, endpoint: &'static str, body: Value, message: impl FnOnce(Answer) -> Message + Send + 'static) {
        let Some(session) = self.session.clone() else { return };
        let (messages, number) = (self.messages.clone(), self.sessions);
        let body = if let Value::Object(body) = body { body } else { Body::new() };
        tokio::spawn(async move {
            let reply = session.post(endpoint, body).await;
            let result = if reply.is_ok() {
                Ok(reply.json)
            } else {
                let reason = reply.json.pointer("/error/message").and_then(Value::as_str);
                Err(reason.unwrap_or("Could not load the queue.").to_owned())
            };
            let _ = messages.send(Message::Of(number, Box::new(message(result))));
        });
    }
    fn emit(&self, event: Event) {
        // Fails when no window is open
        let _ = self.events.send(event);
    }
    fn toast(&self, text: impl Into<String>) {
        self.emit(Event::Toast(text.into()));
    }
    fn publish(&self) {
        let status = self.status();
        self.now.send_if_modified(|now| {
            let changed = now.status != status || now.song.as_ref() != self.queue.current();
            if changed {
                now.song = self.queue.current().cloned();
                now.status = status.clone();
                now.at = Instant::now();
                self.emit(Event::Status(status));
            }
            changed
        });
    }
    fn queue_changed(&self) {
        let queue = Arc::new(self.queue.state());
        self.now.send_modify(|now| now.queue = queue.clone());
        // Before the status, which refers to its rows
        self.emit(Event::Queue(queue));
        self.publish();
    }
    fn set_fullscreen(&self, fullscreen: Option<bool>) {
        self.now.send_if_modified(|now| std::mem::replace(&mut now.fullscreen, fullscreen) != fullscreen);
    }
    fn set_tabs(&mut self, tabs: Tabs) {
        self.tabs = Arc::new(tabs);
        self.now.send_modify(|now| now.tabs = self.tabs.clone());
        self.emit(Event::Tabs(self.tabs.clone()));
    }
    fn status(&self) -> Status {
        Status {
            current: self.queue.current().map(|song| song.id),
            loading: self.loading,
            playing: self.playing,
            stopped: self.stopped,
            buffering: self.buffering,
            position: self.position(),
            duration: self.duration(),
            speed: self.speed,
            shuffle: self.queue.is_shuffled(),
            repeat: self.queue.repeat,
            autoplay: self.choices.autoplay,
            volume: self.settings.volume,
            muted: self.settings.muted,
            has_next: self.queue.has_next(),
            video: self.video,
        }
    }
    fn position(&self) -> f64 {
        self.output.position().filter(|_| self.loaded).unwrap_or(self.start_at)
    }
    fn duration(&self) -> f64 {
        self.seconds.or_else(|| self.queue.current().map(Song::seconds)).unwrap_or_default()
    }

    // The queue

    fn loaded(&mut self, wanted: Option<&str>, result: Answer) {
        self.loading = false;
        match result.map(|response| Page::read(&response)) {
            Ok(mut page) => {
                let tabs = Tabs { video_id: page.video_id.take(), tabs: std::mem::take(&mut page.tabs) };
                if self.queue.load(page, wanted) {
                    self.set_tabs(tabs);
                    self.begin(true);
                    self.emit(Event::Loaded);
                } else {
                    self.toast("This queue is empty.");
                }
            }
            Err(error) => self.toast(error),
        }
        self.publish();
    }
    fn added(&mut self, place: Place, result: Answer) {
        let response = match result {
            Ok(response) => response,
            Err(error) => return self.toast(error),
        };
        let found = response.get("queueDatas").and_then(Value::as_array).into_iter().flatten();
        let songs: Vec<_> = found.filter_map(|data| data.pointer("/content/playlistPanelVideoRenderer").cloned()).collect();
        if songs.is_empty() {
            return;
        }
        let what = if songs.len() == 1 { "Song".into() } else { format!("{} songs", songs.len()) };
        self.toast(format!("{what} {}", if matches!(place, Place::Next) { "will play next" } else { "added to queue" }));
        let started = match place {
            Place::Next | Place::Last => self.queue.insert(songs, matches!(place, Place::Next)),
            Place::After { row, play } => {
                let was_empty = self.queue.current().is_none();
                let first = self.queue.insert_after(songs, row);
                if was_empty && !play {
                    return self.begin(false);
                }
                play && first.is_some_and(|first| self.queue.jump(first))
            }
        };
        if started { self.begin(true) } else { self.queue_changed() }
    }
    fn remove(&mut self, id: ItemId) {
        if !self.queue.remove(id) {
            self.queue_changed();
        } else if self.queue.current().is_some() {
            self.begin(self.playing);
        } else {
            self.stop();
            self.queue_changed();
        }
    }
    /// Near the end, asks for more songs.
    fn extend(&mut self, now: bool) {
        let Some(more) = self.queue.wants_more(self.choices.autoplay, now).filter(|_| !self.extending) else { return };
        self.extending = true;
        let by_automix = matches!(more, More::Automix(_));
        let body = match more {
            More::Continuation(continuation) => json!({ "continuation": continuation }),
            More::Automix(endpoint) => watch_body(&endpoint),
        };
        let request = self.request;
        self.ask("next", body, move |result| Message::Extended { request, by_automix, result });
    }
    fn refresh_tabs(&mut self) {
        let Some(song) = self.queue.current().filter(|song| self.tabs.video_id.as_ref() != Some(&song.video_id)) else { return };
        let video_id = song.video_id.clone();
        self.set_tabs(Tabs { video_id: Some(video_id.clone()), tabs: Vec::new() });
        let body = json!({ "videoId": video_id, "playlistId": self.queue.playlist_id() });
        self.ask("next", body, move |result| Message::Tabs { video_id, result });
    }
    fn got_tabs(&mut self, video_id: &str, result: Answer) {
        let Ok(page) = result.map(|response| Page::read(&response)) else { return };
        // A recorded response may be about a different song of the same playlist
        if page.video_id.as_deref() == Some(video_id) && self.queue.current().is_some_and(|song| song.video_id == video_id) {
            self.set_tabs(Tabs { video_id: page.video_id, tabs: page.tabs });
        }
    }

    // The sound

    fn unload(&mut self) {
        self.let_go();
        self.fading = false;
        self.output.unload();
    }
    /// The output may still play it, but it isn't the current one any more.
    fn let_go(&mut self) {
        self.opening += 1;
        self.loaded = false;
        (self.seconds, self.loudness_db, self.start_at, self.heard) = (None, 0., 0., Some(0.));
        self.video = None;
    }
    fn stop(&mut self) {
        self.unload();
        (self.playing, self.buffering, self.stopped) = (false, false, true);
    }
    /// Starts the current song.
    fn begin(&mut self, play: bool) {
        self.unload();
        self.start_current(play);
    }
    /// Goes on to the next song while the current one still plays.
    fn crossfade(&mut self) {
        if self.queue.repeat != Repeat::One && self.queue.next() {
            self.let_go();
            self.fading = true;
            self.start_current(true);
        }
    }
    fn start_current(&mut self, play: bool) {
        self.queue_changed();
        self.set_playing(play);
        self.extend(false);
    }
    fn set_playing(&mut self, playing: bool) {
        let Some(song) = self.queue.current() else { return };
        let video_id = song.video_id.clone();
        self.playing = playing;
        self.stopped &= !playing;
        self.buffering = playing && !self.loaded;
        if self.loaded || self.fading {
            self.output.set_playing(playing);
        }
        if !self.loaded && playing {
            self.opening += 1;
            let Some(session) = self.session.clone() else { return };
            // A server of one's own needs no components
            if session.account().is_none() && self.backend.components().state().borrow().getting_ready {
                self.toast("Getting ready to play songs. This happens once.");
            }
            let (opening, messages) = (self.opening, self.messages.clone());
            tokio::spawn(async move {
                let result = session.audio(&video_id).await;
                let _ = messages.send(Message::Opened { opening, result });
            });
        }
        self.publish();
    }
    /// So that it follows without a pause.
    fn prepare_next(&mut self) {
        if !self.loaded || self.buffering || self.position() < SETTLED {
            return;
        }
        let Some(next) = self.queue.peek_next().map(|song| song.video_id.clone()) else { return };
        if self.prepared.as_ref() != Some(&next) {
            self.prepared = Some(next.clone());
            let Some(session) = self.session.clone() else { return };
            tokio::spawn(async move { session.prepare(&next).await });
        }
    }
    /// Called once a second while something plays.
    fn count(&mut self) {
        let Some(heard) = self.heard.as_mut().filter(|_| self.loaded && !self.buffering) else { return };
        *heard += RESYNC.as_secs_f64() * self.speed;
        let heard = *heard;
        if heard >= (self.duration() / 2.).min(LONG_ENOUGH)
            && let (Some(song), Some(session)) = (self.queue.current(), self.session.clone())
        {
            let since = now() - (heard / self.speed * 1000.) as i64;
            session.played(&song.video_id, since);
            tokio::spawn(async move { session.report_plays().await });
            self.heard = None;
        }
    }
    fn play_audio(&mut self, audio: Audio) {
        (self.seconds, self.loudness_db) = (audio.seconds, audio.loudness_db);
        let video = audio.video.filter(|video| self.queue.current().is_some_and(|song| song.is_seen_in(video)));
        self.video = video.map(|Video { width, height, .. }| Shape { width, height });
        self.loaded = true;
        self.tell_playing();
        self.output.load(Load {
            id: self.opening,
            media: audio.media,
            ahead: (self.choices.preferences.crossfade > 0).then_some(audio.again),
            seconds: audio.seconds,
            level: self.level(),
            at: self.start_at,
            play: self.playing,
            crossfade: std::mem::take(&mut self.fading),
        });
        self.publish();
    }
    fn tell_playing(&self) {
        let (Some(song), Some(session)) = (self.queue.current(), self.session.clone()) else { return };
        let video_id = song.video_id.clone();
        tokio::spawn(async move { session.now_playing(&video_id).await });
    }
    fn hear(&mut self, event: audio::Event) {
        match event {
            audio::Event::Playing => {
                self.failures = 0;
                self.buffering = false;
            }
            audio::Event::Waiting => self.buffering = self.playing,
            audio::Event::Ending => self.crossfade(),
            audio::Event::Ended => self.ended(),
            audio::Event::Failed(reason) => self.failed(reason),
        }
        self.publish();
    }
    fn ended(&mut self) {
        if self.queue.repeat == Repeat::One {
            self.heard = Some(0.);
            self.tell_playing();
            return self.jump_to(0.);
        }
        if self.queue.next() {
            self.begin(true);
        } else {
            // Pressing play starts it over
            self.stop();
        }
    }
    /// Skips a song that won't play, but gives up after a few.
    fn failed(&mut self, reason: String) {
        self.toast(reason);
        self.failures += 1;
        if self.playing && self.failures < MAX_FAILURES && self.queue.advance() {
            return self.begin(true);
        }
        self.failures = 0;
        self.stop();
        self.publish();
    }
    fn seek(&mut self, seconds: f64) {
        if self.queue.current().is_none() || !seconds.is_finite() {
            return;
        }
        let to = seconds.clamp(0., self.duration());
        self.jump_to(to);
        // There may be little time left for it
        self.prepare_next();
    }
    fn jump_to(&mut self, to: f64) {
        self.start_at = to;
        if self.loaded {
            self.output.seek(to);
        }
        let status = self.status();
        // Told even if it is where it was: a window may have moved ahead
        self.now.send_modify(|now| {
            now.status = status.clone();
            now.at = Instant::now();
            now.seeks += 1;
        });
        self.emit(Event::Status(status));
    }
    fn apply_volume(&self) {
        self.output.set_volume(if self.settings.muted { 0. } else { self.settings.volume / 100. });
    }
    fn apply_crossfade(&self) {
        self.output.set_crossfade(self.choices.preferences.crossfade.into());
    }
    /// Turns loud songs down to the common level. Quiet ones stay, as on YouTube: there is no headroom to raise them.
    fn level(&self) -> f32 {
        let excess = if self.choices.preferences.even_loudness { self.loudness_db.max(0.) } else { 0. };
        10f64.powf(-excess / 20.) as f32
    }
}

/// What anyone at the computer may do while a profile is locked: nothing that shows or changes what is in it.
fn is_harmless(command: &Command) -> bool {
    use Command::*;
    matches!(
        command,
        Toggle
            | Play
            | Pause
            | Stop
            | Next
            | Previous
            | SkipNext
            | SkipPrevious
            | Seek(_)
            | SeekBy(_)
            | SetVolume { .. }
            | Show { .. }
            | SetFullscreen(_)
            | WindowIsFullscreen(_)
            | Quit
    )
}

fn watch_body(endpoint: &WatchEndpoint) -> Value {
    serde_json::to_value(endpoint).unwrap_or_default()
}
fn queue_body(target: &LikeTarget) -> Value {
    match (&target.video_id, &target.playlist_id) {
        (Some(video_id), _) => json!({ "videoIds": [video_id] }),
        (None, playlist_id) => json!({ "playlistId": playlist_id }),
    }
}
