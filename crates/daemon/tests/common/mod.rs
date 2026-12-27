//! The background process as the window sees it: over its socket, muted, in a home of its own.
#![allow(dead_code, reason = "not every test needs all of it")]
use std::{fs, sync::Arc, time::Duration};

use avocado_daemon::{
    Keyring, Options,
    client::Client,
    instance::{Address, Paths},
    protocol::{Command, Event, Preferences, ProfilesState, QueueState, Status, Task},
    serve,
};
use avocado_innertube::server::Server;
use avocado_testkit::Catalog;
use serde_json::json;
use tempfile::TempDir;
use tokio::{
    sync::mpsc::{UnboundedReceiver, UnboundedSender},
    task::JoinHandle,
    time::{sleep, timeout},
};

pub const PATIENCE: Duration = Duration::from_secs(20);

pub struct Running {
    pub client: Client,
    pub address: Address,
    pub paths: Paths,
    pub process: JoinHandle<anyhow::Result<()>>,
    pub server: Option<Arc<dyn Server>>,
    pub keyring: Option<Keyring>,
    pub _home: TempDir,
}
pub async fn start() -> Running {
    start_with(Some(Arc::new(Catalog::new()))).await
}
/// None: YouTube Music.
pub async fn start_with(server: Option<Arc<dyn Server>>) -> Running {
    start_with_keyring(server, None).await
}
pub async fn start_with_keyring(server: Option<Arc<dyn Server>>, keyring: Option<Keyring>) -> Running {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::inside(home.path());
    fs::create_dir_all(&paths.config).unwrap();
    fs::write(paths.config.join("settings.json"), json!({ "muted": true }).to_string()).unwrap();
    let (address, process) = launch(&paths, server.clone(), keyring.clone()).await;
    Running { client: Client::new(&address).unwrap(), address, paths, process, server, keyring, _home: home }
}
pub async fn launch(paths: &Paths, server: Option<Arc<dyn Server>>, keyring: Option<Keyring>) -> (Address, JoinHandle<anyhow::Result<()>>) {
    let process = tokio::spawn({
        let paths = paths.clone();
        async move { serve(&paths, Options { headless: true, server, keyring, ..Options::default() }).await }
    });
    let address = timeout(PATIENCE, async {
        loop {
            if let Some(address) = Address::read(paths) {
                return address;
            }
            sleep(Duration::from_millis(10)).await;
        }
    });
    (address.await.unwrap(), process)
}
impl Running {
    pub async fn ended(&mut self) {
        timeout(PATIENCE, &mut self.process).await.expect("it ends").unwrap().unwrap();
        self.process = tokio::spawn(async { Ok(()) });
    }
    pub async fn restart(&mut self) {
        self.ended().await;
        (self.address, self.process) = launch(&self.paths, self.server.clone(), self.keyring.clone()).await;
        self.client = Client::new(&self.address).unwrap();
    }
}

/// A connected window that keeps what it was told.
pub struct Window {
    pub commands: UnboundedSender<Command>,
    pub events: UnboundedReceiver<Event>,
    pub queue: Arc<QueueState>,
    pub status: Status,
    pub toasts: Vec<String>,
    pub loaded: bool,
    pub fullscreen: bool,
    pub preferences: Preferences,
    pub profiles: Arc<ProfilesState>,
    pub tasks: Arc<Vec<Task>>,
}
impl Window {
    pub async fn open(running: &Running) -> Self {
        let (commands, events) = running.client.connect().await.unwrap();
        let mut window = Self {
            commands,
            events,
            queue: Default::default(),
            status: Status::default(),
            toasts: vec![],
            loaded: false,
            fullscreen: false,
            preferences: Preferences::default(),
            profiles: Arc::default(),
            tasks: Arc::default(),
        };
        // Zero until the first status
        window.until("the first status", |window| window.status.volume > 0.).await;
        // The last of what a new window is told
        window.until("the profiles", |window| !window.profiles.profiles.is_empty()).await;
        window
    }
    pub fn send(&self, command: Command) {
        self.commands.send(command).unwrap();
    }
    pub async fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let wait = async {
            while !done(self) {
                match self.events.recv().await.expect("still connected") {
                    Event::Queue(queue) => self.queue = queue,
                    Event::Status(status) => self.status = status,
                    Event::Toast(text) => self.toasts.push(text),
                    Event::Loaded => self.loaded = true,
                    Event::Fullscreen(on) => self.fullscreen = on,
                    Event::Preferences(preferences) => self.preferences = preferences,
                    Event::Profiles(profiles) => self.profiles = profiles,
                    Event::Tasks(tasks) => self.tasks = tasks,
                    Event::Tabs(_) | Event::Components(_) | Event::Package(_) | Event::Library | Event::Show { .. } | Event::Quit => {}
                }
            }
        };
        if timeout(PATIENCE, wait).await.is_err() {
            panic!("never happened: {what}; {:?} {:?}", self.status, self.toasts);
        }
    }
    pub fn order(&self) -> Vec<&str> {
        self.queue.items.iter().filter_map(|item| item.data["videoId"].as_str()).collect()
    }
}
