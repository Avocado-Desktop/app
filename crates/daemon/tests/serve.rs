//! The background process as the window sees it: over its socket, muted, in a home of its own.
use std::{
    fs,
    time::{Duration, Instant},
};

use avocado_daemon::{
    Options,
    client::Client,
    instance::{Address, Paths},
    protocol::{Command, Event, Preference, Preferences, QueueState, Repeat, Source, Status},
    serve,
};
use avocado_innertube::{LikeTarget, WatchEndpoint};
use serde_json::json;
use tempfile::TempDir;
use tokio::{
    sync::mpsc::{UnboundedReceiver, UnboundedSender},
    task::JoinHandle,
    time::{sleep, timeout},
};

const SONG: &str = "1hjkiss1nvf";
const PLAYLIST: &str = "PLinboxzero";
const PATIENCE: Duration = Duration::from_secs(20);

struct Running {
    client: Client,
    address: Address,
    paths: Paths,
    process: JoinHandle<anyhow::Result<()>>,
    source: Source,
    _home: TempDir,
}
async fn start(source: Source) -> Running {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::inside(home.path());
    fs::create_dir_all(&paths.config).unwrap();
    fs::write(paths.config.join("settings.json"), json!({ "muted": true }).to_string()).unwrap();
    let (address, process) = launch(&paths, source).await;
    Running { client: Client::new(&address).unwrap(), address, paths, process, source, _home: home }
}
async fn launch(paths: &Paths, source: Source) -> (Address, JoinHandle<anyhow::Result<()>>) {
    let process = tokio::spawn({
        let paths = paths.clone();
        async move { serve(&paths, Options { headless: true, source: Some(source), ..Options::default() }).await }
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
    async fn ended(&mut self) {
        timeout(PATIENCE, &mut self.process).await.expect("it ends").unwrap().unwrap();
        self.process = tokio::spawn(async { Ok(()) });
    }
    async fn restart(&mut self) {
        self.ended().await;
        (self.address, self.process) = launch(&self.paths, self.source).await;
        self.client = Client::new(&self.address).unwrap();
    }
}

/// A connected window that keeps what it was told.
struct Window {
    commands: UnboundedSender<Command>,
    events: UnboundedReceiver<Event>,
    queue: std::sync::Arc<QueueState>,
    status: Status,
    toasts: Vec<String>,
    loaded: bool,
    fullscreen: bool,
    preferences: Preferences,
}
impl Window {
    async fn open(running: &Running) -> Self {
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
        };
        // Zero until the first status
        window.until("the first status", |window| window.status.volume > 0.).await;
        // The last of what a new window is told
        while !matches!(window.events.recv().await, Some(Event::Preferences(preferences)) if { window.preferences = preferences; true }) {}
        window
    }
    fn send(&self, command: Command) {
        self.commands.send(command).unwrap();
    }
    async fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let wait = async {
            while !done(self) {
                match self.events.recv().await.expect("still connected") {
                    Event::Queue(queue) => self.queue = queue,
                    Event::Status(status) => self.status = status,
                    Event::Toast(text) => self.toasts.push(text),
                    Event::Loaded => self.loaded = true,
                    Event::Fullscreen(on) => self.fullscreen = on,
                    Event::Preferences(preferences) => self.preferences = preferences,
                    Event::Tabs(_) | Event::Components(_) | Event::Show { .. } | Event::Quit => {}
                }
            }
        };
        if timeout(PATIENCE, wait).await.is_err() {
            panic!("never happened: {what}; {:?} {:?}", self.status, self.toasts);
        }
    }
    fn order(&self) -> Vec<&str> {
        self.queue.items.iter().filter_map(|item| item.data["videoId"].as_str()).collect()
    }
}
fn playlist() -> Command {
    Command::Load(WatchEndpoint { playlist_id: Some(PLAYLIST.into()), ..WatchEndpoint::default() })
}

#[tokio::test(flavor = "multi_thread")]
async fn only_who_knows_the_token_gets_an_answer() {
    let running = start(Source::Catalog).await;
    let stranger = Client::new(&Address { token: "guess".into(), ..running.address.clone() }).unwrap();
    assert!(stranger.health().await.is_err());
    assert!(stranger.connect().await.is_err());
    assert_eq!(stranger.file("/img/x.svg").await.unwrap().0, 401);
    assert!(running.client.file("https://example.com/").await.is_err(), "the token must stay here");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = running.paths.runtime.join("serve.json");
        assert_eq!(fs::metadata(file).unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert_eq!(running.client.health().await.unwrap().windows, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn pages_covers_and_errors() {
    let running = start(Source::Catalog).await;
    let home = running.client.post("browse", json!({ "browseId": "FEmusic_home" })).await.unwrap();
    assert!(home.get("contents").is_some() && home.get("responseContext").is_some());
    let missing = running.client.post("browse", json!({ "browseId": "VLnope" })).await.unwrap_err();
    assert_eq!(missing.to_string(), "Requested entity was not found.");
    let nonsense = running.client.post("nonsense", json!({})).await.unwrap_err();
    assert_eq!(nonsense.to_string(), "There is no such endpoint.");

    let (status, svg) = running.client.file("/img/anything.svg").await.unwrap();
    assert_eq!((status, svg.starts_with(b"<svg")), (200, true));

    let http = reqwest::Client::new();
    let sent = http.post(format!("{}/youtubei/v1/browse", running.address.url)).bearer_auth(&running.address.token).body("[1]").send();
    let refused = sent.await.unwrap();
    assert_eq!(refused.status(), 400);
    assert_eq!(refused.json::<serde_json::Value>().await.unwrap()["error"]["status"], "INVALID_ARGUMENT");

    let range = |range: &'static str| {
        let url = format!("{}/videoplayback?id={SONG}", running.address.url);
        http.get(url).bearer_auth(&running.address.token).header("range", range).send()
    };
    let part = range("bytes=10-99").await.unwrap();
    assert_eq!(part.status(), 206);
    assert!(part.headers()["content-range"].to_str().unwrap().starts_with("bytes 10-99/"));
    assert_eq!(part.bytes().await.unwrap().len(), 90);
    assert_eq!(range("bytes=999999999-").await.unwrap().status(), 416);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_queue_is_loaded_and_changed() {
    let running = start(Source::Catalog).await;
    let mut window = Window::open(&running).await;
    window.send(playlist());
    window.until("loading", |window| window.loaded).await;
    let first = window.order()[0].to_owned();
    assert_eq!(window.status.current, Some(window.queue.items[0].id));

    window.send(Command::Add { target: LikeTarget { video_id: Some(SONG.into()), playlist_id: None }, next: true });
    window.until("a song plays next", |window| window.order().get(1) == Some(&SONG)).await;
    assert!(window.toasts.contains(&"Song will play next".to_owned()));

    window.send(Command::CycleRepeat);
    window.until("repeat", |window| window.status.repeat == Repeat::All).await;
    window.send(Command::Next);
    let added = window.queue.items[1].id;
    window.until("the next song", |window| window.status.current == Some(added)).await;
    window.send(Command::Remove(added));
    window.until("it is gone", |window| window.order().get(1) != Some(&SONG)).await;
    assert_eq!(window.order()[0], first);

    // A second window sees the same
    let other = Window::open(&running).await;
    assert_eq!(other.queue, window.queue);
}

#[tokio::test(flavor = "multi_thread")]
async fn modes_apply_to_every_window() {
    let running = start(Source::Catalog).await;
    let mut window = Window::open(&running).await;
    let mut other = Window::open(&running).await;
    window.send(playlist());
    window.until("loading", |window| window.loaded).await;
    let order = window.queue.items.clone();
    window.send(Command::SetShuffle(true));
    window.send(Command::SetSpeed(9.));
    window.send(Command::SetRepeat(Repeat::One));
    window.send(Command::SetFullscreen(true));
    window.send(Command::Stop);
    let set = |window: &Window| {
        let status = &window.status;
        status.shuffle && status.speed == 2. && status.repeat == Repeat::One && status.stopped && window.fullscreen
    };
    window.until("all modes", set).await;
    other.until("all modes there too", set).await;
    assert_eq!((window.status.playing, window.status.position), (false, 0.));
    window.send(Command::SetShuffle(false));
    window.until("the old order", |window| !window.status.shuffle).await;
    assert_eq!(window.queue.items, order);
}

/// Needs a sound device, which a build server does not have.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a sound device"]
async fn a_song_plays_seeks_and_goes_on_to_the_next() {
    let running = start(Source::Catalog).await;
    let mut window = Window::open(&running).await;
    window.send(playlist());
    window.until("sound", |window| window.status.playing && !window.status.buffering && window.status.position > 0.).await;
    let current = window.status.current;
    window.send(Command::Seek(30.));
    window.until("the seek", |window| (30. ..31.).contains(&window.status.position)).await;
    window.send(Command::Pause);
    window.until("the pause", |window| !window.status.playing).await;
    let paused_at = window.status.position;
    sleep(Duration::from_millis(300)).await;
    window.send(Command::Toggle);
    window.until("it goes on", |window| window.status.playing).await;
    assert!((window.status.position - paused_at).abs() < 0.5, "{} {paused_at}", window.status.position);
    window.send(Command::SetSpeed(2.));
    window.until("double speed", |window| window.status.speed == 2.).await;
    // Reports come once a second
    let (from, since) = (window.status.position, Instant::now());
    window.until("a few seconds", |window| window.status.position > from + 4.).await;
    let took = since.elapsed().as_secs_f64();
    assert!((1.5..3.5).contains(&took), "4 seconds at double speed took {took}");
    window.send(Command::Seek(window.status.duration - 1.));
    window.until("the next song", |window| window.status.current != current && window.status.position > 0.).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a sound device"]
async fn the_next_song_starts_before_the_end() {
    let running = start(Source::Catalog).await;
    let mut window = Window::open(&running).await;
    window.send(Command::Prefer(Preference::Crossfade(4)));
    window.send(playlist());
    let plays = |window: &Window| window.status.playing && !window.status.buffering && window.status.position > 0.;
    window.until("sound", plays).await;
    let first = window.status.current;
    window.send(Command::Seek(window.status.duration - 6.));
    let since = Instant::now();
    window.until("the next song", |window| window.status.current != first && plays(window)).await;
    let took = since.elapsed().as_secs_f64();
    assert!((1.5..4.).contains(&took), "it came after {took} s instead of 2");
    // Not while the same song repeats
    let second = window.status.current;
    window.send(Command::SetRepeat(Repeat::One));
    window.send(Command::Seek(window.status.duration - 3.));
    window.until("the seek", |window| window.status.position > 10.).await;
    let since = Instant::now();
    window.until("the start again", |window| window.status.position < 2.).await;
    assert_eq!(window.status.current, second);
    let took = since.elapsed().as_secs_f64();
    assert!((2.5..4.).contains(&took), "it started over after {took} s instead of 3");
}

/// Asks YouTube itself.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a sound device and YouTube"]
async fn a_real_song_plays_to_its_end() {
    let running = start(Source::Live).await;
    let mut window = Window::open(&running).await;
    window.send(Command::Load(WatchEndpoint { video_id: Some("hLQl3WQQoQ0".into()), ..WatchEndpoint::default() }));
    // The components are installed first
    timeout(Duration::from_secs(300), async {
        while !window.toasts.iter().any(|text| text.starts_with("Getting ready")) || window.status.buffering || window.status.position == 0.
        {
            let Some(event) = window.events.recv().await else { panic!("the connection was lost") };
            match event {
                Event::Status(status) => window.status = status,
                Event::Toast(text) => window.toasts.push(text),
                _ => {}
            }
        }
    })
    .await
    .expect("sound");
    assert!(window.status.duration > 200.);
    let current = window.status.current;
    window.send(Command::Seek(window.status.duration - 3.));
    window.until("the next song", |window| window.status.current != current && window.status.position > 0.).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn it_ends_when_told_to_or_when_nobody_is_left() {
    let running = start(Source::Catalog).await;
    // Without a tray icon, the last window takes the process with it
    drop(Window::open(&running).await);
    timeout(PATIENCE, running.process).await.expect("it ends by itself").unwrap().unwrap();
    assert!(Address::read(&running.paths).is_none());

    let running = start(Source::Catalog).await;
    running.client.send(&Command::Quit).await.unwrap();
    timeout(PATIENCE, running.process).await.expect("it quits").unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_queue_is_there_again_after_a_restart() {
    let mut running = start(Source::Catalog).await;
    let mut window = Window::open(&running).await;
    window.send(playlist());
    window.until("a queue", |window| window.loaded && window.queue.items.len() > 2).await;
    let third = window.queue.items[2].id;
    window.send(Command::Jump(third));
    window.send(Command::Pause);
    window.send(Command::Seek(30.));
    window.until("the place", |window| window.status.current == Some(third) && window.status.position == 30.).await;
    let order: Vec<_> = window.order().iter().map(|id| id.to_string()).collect();

    window.send(Command::Quit);
    running.restart().await;
    let mut window = Window::open(&running).await;
    window.until("the old queue", |window| !window.queue.items.is_empty() && window.status.current == Some(third)).await;
    assert_eq!(window.order(), order);
    assert_eq!((window.status.position, window.status.playing), (30., false));

    // Not if that isn't wanted
    window.send(Command::Prefer(Preference::Resume(false)));
    window.send(Command::Quit);
    running.restart().await;
    let window = Window::open(&running).await;
    assert!(window.queue.items.is_empty() && !window.preferences.resume);
    // A damaged file is no obstacle
    window.send(Command::Prefer(Preference::Resume(true)));
    window.send(Command::Quit);
    running.ended().await;
    fs::write(running.paths.data.join("queue-catalog.json"), r#"{ "position": 1, "queue": { "songs": [] } }"#).unwrap();
    running.restart().await;
    assert!(Window::open(&running).await.queue.items.is_empty());
}
