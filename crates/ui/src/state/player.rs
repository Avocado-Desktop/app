use std::{collections::HashMap, rc::Rc, time::Instant};

use avocado_daemon::protocol::{Command, Event, ItemId, Preferences, QueueState, Status, Tabs};
use avocado_innertube::{ChipCloudRenderer, Endpoint, MusicQueueHeaderRenderer, PlaylistPanelVideoRenderer, Renderer, TabRenderer};
use gpui_kit::{Context, EventEmitter, SharedString};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;

use super::{LibraryEvent, stores};
use crate::net::Api;

/// A row of the queue.
pub struct Item {
    pub id: ItemId,
    pub song: PlaylistPanelVideoRenderer,
}

pub enum PlayerEvent {
    /// A queue was asked for and is there.
    Loaded,
    Toast(SharedString),
    /// The window should come forward.
    Show,
    /// The window should fill the screen, or stop doing so.
    Fullscreen(bool),
    Quit,
    /// The background process went away.
    Lost,
}

/// Mirrors the background process, which owns the queue and the sound.
pub struct Player {
    preferences: Preferences,
    commands: Option<UnboundedSender<Command>>,
    queue: Vec<Rc<Item>>,
    playlist_id: Option<String>,
    has_automix: bool,
    has_more: bool,
    header: Option<MusicQueueHeaderRenderer>,
    chips: Option<Rc<ChipCloudRenderer>>,
    status: Status,
    /// When `status` was true.
    at: Instant,
    tabs: Vec<Rc<TabRenderer>>,
    tabs_of: Option<String>,
}
impl EventEmitter<PlayerEvent> for Player {}

impl Player {
    pub fn new(api: Api, cx: &mut Context<Self>) -> Self {
        let client = api.client().clone();
        let connecting = api.runtime().spawn(async move { client.connect().await });
        cx.spawn(async move |this, cx| {
            match connecting.await {
                Ok(Ok((commands, mut events))) => {
                    let _ = this.update(cx, |this, _| this.commands = Some(commands));
                    while let Some(event) = events.recv().await {
                        if this.update(cx, |this, cx| this.receive(event, cx)).is_err() {
                            return;
                        }
                    }
                }
                Ok(Err(error)) => tracing::error!("No connection to the background process: {error:#}"),
                Err(error) => tracing::error!("{error}"),
            }
            let _ = this.update(cx, |this, cx| {
                this.commands = None;
                cx.emit(PlayerEvent::Lost);
            });
        })
        .detach();
        Self {
            commands: None,
            preferences: Preferences::default(),
            queue: vec![],
            playlist_id: None,
            has_automix: false,
            has_more: false,
            header: None,
            chips: None,
            status: Status::default(),
            at: Instant::now(),
            tabs: vec![],
            tabs_of: None,
        }
    }

    pub fn is_connected(&self) -> bool {
        self.commands.is_some()
    }
    pub fn queue(&self) -> &[Rc<Item>] {
        &self.queue
    }
    pub fn current(&self) -> Option<&Rc<Item>> {
        self.queue.get(self.index()?)
    }
    pub fn index(&self) -> Option<usize> {
        self.queue.iter().position(|item| Some(item.id) == self.status.current)
    }
    pub fn status(&self) -> &Status {
        &self.status
    }
    pub fn is_playing(&self) -> bool {
        self.status.playing
    }
    /// Neither playing nor paused yet.
    pub fn is_waiting(&self) -> bool {
        self.status.loading || self.status.buffering
    }
    pub fn has_automix(&self) -> bool {
        self.has_automix
    }
    pub fn has_more(&self) -> bool {
        self.has_more
    }
    pub fn header(&self) -> Option<&MusicQueueHeaderRenderer> {
        self.header.as_ref()
    }
    pub fn chips(&self) -> Option<&Rc<ChipCloudRenderer>> {
        self.chips.as_ref()
    }
    /// Of the current song, without the queue's own.
    pub fn tabs(&self) -> &[Rc<TabRenderer>] {
        let current = self.current().map(|item| &item.song.video_id);
        if current == self.tabs_of.as_ref() { &self.tabs } else { &[] }
    }
    /// Moves on by itself between two reports.
    pub fn position(&self) -> f64 {
        self.status.position_after(self.at.elapsed())
    }
    /// Whether playing this would mean what is already on.
    pub fn matches(&self, endpoint: Option<&Endpoint>) -> bool {
        let (Some(current), Some(endpoint)) = (self.current(), endpoint) else { return false };
        match endpoint {
            Endpoint::WatchPlaylist(list) => list.playlist_id.is_some() && list.playlist_id == self.playlist_id,
            Endpoint::Watch(song) => song.video_id.as_ref() == Some(&current.song.video_id),
            _ => false,
        }
    }

    pub fn send(&self, command: Command) {
        if let Some(commands) = &self.commands {
            // Fails only once the connection is gone, which is reported separately
            let _ = commands.send(command);
        }
    }
    /// Shown at once, without waiting for the answer.
    pub fn seek(&mut self, position: f64, cx: &mut Context<Self>) {
        self.status.position = position.clamp(0., self.status.duration.max(0.));
        self.at = Instant::now();
        self.send(Command::Seek(self.status.position));
        cx.notify();
    }
    pub fn set_volume(&mut self, volume: f32, muted: bool, cx: &mut Context<Self>) {
        self.status.volume = volume.clamp(0., 100.);
        self.status.muted = muted;
        self.send(Command::SetVolume { volume: self.status.volume, muted });
        cx.notify();
    }

    pub fn preferences(&self) -> Preferences {
        self.preferences
    }

    fn receive(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Queue(queue) => self.receive_queue(&queue, cx),
            Event::Status(status) => {
                // The position alone changes every second, and only the seek bar follows it
                let silent = Status { position: self.status.position, ..status.clone() } == self.status;
                let jumped = (status.position - self.position()).abs() > 1.;
                self.status = status;
                self.at = Instant::now();
                if !silent || jumped {
                    cx.notify();
                }
            }
            Event::Tabs(tabs) => {
                let Tabs { video_id, tabs } = &*tabs;
                self.tabs_of = video_id.clone();
                let tabs = tabs.iter().filter_map(|node| read::<TabRenderer>(node.get("tabRenderer")?));
                // The comments on an episode come in parts of another kind, which nothing here draws
                let empty =
                    |tab: &TabRenderer| matches!(&tab.content, Some(Renderer::SectionListRenderer(list)) if list.contents.is_empty());
                self.tabs = tabs.filter(|tab| !empty(tab)).map(Rc::new).collect();
                cx.notify();
            }
            Event::Components(state) => stores(cx).components.clone().update(cx, |components, cx| components.receive(&state, cx)),
            Event::Package(state) => stores(cx).package.clone().update(cx, |package, cx| package.receive(&state, cx)),
            Event::Tasks(all) => stores(cx).tasks.clone().update(cx, |tasks, cx| tasks.receive(all, cx)),
            Event::Preferences(preferences) => {
                self.preferences = preferences;
                cx.notify();
            }
            Event::Profiles(state) => stores(cx).profiles.clone().update(cx, |profiles, cx| profiles.receive(state, cx)),
            Event::Library => stores(cx).library.clone().update(cx, |_, cx| cx.emit(LibraryEvent::Edited)),
            Event::Loaded => cx.emit(PlayerEvent::Loaded),
            Event::Toast(text) => cx.emit(PlayerEvent::Toast(text.into())),
            Event::Show { .. } => cx.emit(PlayerEvent::Show),
            Event::Fullscreen(on) => cx.emit(PlayerEvent::Fullscreen(on)),
            Event::Quit => cx.emit(PlayerEvent::Quit),
        }
    }
    fn receive_queue(&mut self, state: &QueueState, cx: &mut Context<Self>) {
        // A row never changes, so only new ones need reading
        let mut known: HashMap<ItemId, Rc<Item>> = self.queue.drain(..).map(|item| (item.id, item)).collect();
        self.queue = state
            .items
            .iter()
            .filter_map(|item| known.remove(&item.id).or_else(|| Some(Rc::new(Item { id: item.id, song: read(&item.data)? }))))
            .collect();
        self.playlist_id = state.playlist_id.clone();
        self.has_automix = state.has_automix;
        self.has_more = state.has_more;
        self.header = read(&state.header);
        self.chips = read(&state.chips).map(Rc::new);
        cx.notify();
    }
}

fn read<T: DeserializeOwned>(json: &Value) -> Option<T> {
    if json.is_null() {
        return None;
    }
    T::deserialize(json).inspect_err(|error| tracing::warn!("{}: {error}", std::any::type_name::<T>())).ok()
}
