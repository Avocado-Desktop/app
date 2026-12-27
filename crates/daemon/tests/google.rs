//! A profile that is signed in to YouTube Music, against a Google that is made up.
mod common;

use std::{
    io::Write,
    sync::{Arc, LazyLock, Mutex},
};

use avocado_daemon::{
    Keyring, Options, Site,
    client::Client,
    instance::{Address, Paths},
    protocol::{Color, Command, Pin, ProfileKind, ProfileRequest},
    serve,
};
use avocado_innertube::WatchEndpoint;
use avocado_testkit::{
    Catalog,
    google::{GUARDED, Google, OPEN, SECRET},
};
use serde_json::{Value, json};
use tokio::time::sleep;

use common::*;

/// Everything that was logged by any test in here, however unimportant.
static LOG: LazyLock<Arc<Mutex<Vec<u8>>>> = LazyLock::new(|| {
    struct Log(Arc<Mutex<Vec<u8>>>);
    impl Write for Log {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let log = Arc::<Mutex<Vec<u8>>>::default();
    let writer = log.clone();
    let everything = tracing::level_filters::LevelFilter::TRACE;
    tracing_subscriber::fmt().with_max_level(everything).with_writer(move || Log(writer.clone())).init();
    log
});

struct Trial {
    google: Google,
    paths: Paths,
    keyring: Option<Keyring>,
    running: Running,
    window: Window,
}
async fn launch(paths: &Paths, google: &Google, keyring: Option<Keyring>) -> (Address, tokio::task::JoinHandle<anyhow::Result<()>>) {
    let options = Options {
        headless: true,
        server: Some(Arc::new(Catalog::new())),
        components: Some(google.components()),
        google: Some(Site { music: google.address(), renewal: google.renewal() }),
        keyring,
        ..Options::default()
    };
    let paths = paths.clone();
    let process = tokio::spawn({
        let paths = paths.clone();
        async move { serve(&paths, options).await }
    });
    loop {
        if let Some(address) = Address::read(&paths) {
            return (address, process);
        }
        sleep(std::time::Duration::from_millis(10)).await;
    }
}
impl Trial {
    async fn new(keyring: Option<Keyring>) -> Self {
        LazyLock::force(&LOG);
        let google = Google::start().await;
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::inside(home.path());
        std::fs::create_dir_all(&paths.config).unwrap();
        std::fs::write(paths.config.join("settings.json"), json!({ "muted": true }).to_string()).unwrap();
        let (address, process) = launch(&paths, &google, keyring.clone()).await;
        let running = Running {
            client: Client::new(&address).unwrap(),
            address,
            paths: paths.clone(),
            process,
            server: None,
            keyring: None,
            _home: home,
        };
        let window = Window::open(&running).await;
        Self { google, paths, keyring, running, window }
    }
    async fn ask(&self, request: ProfileRequest) -> Result<Value, String> {
        self.running.client.profiles(&request).await.map_err(|error| error.to_string())
    }
    async fn connect(&self, channel: usize, name: &str, pin: Option<&str>) -> Result<Value, String> {
        let pin = pin.map(|pin| Pin(pin.into()));
        self.ask(ProfileRequest::ConnectGoogle { channel, name: name.into(), color: Color::Blue, pin }).await
    }
    async fn post(&self, endpoint: &str, body: Value) -> Result<Value, String> {
        self.running.client.post(endpoint, body).await.map_err(|error| error.to_string())
    }
    async fn page(&self, id: &str) -> Result<String, String> {
        Ok(self.post("browse", json!({ "browseId": id })).await?["page"].as_str().unwrap_or_default().into())
    }
    async fn restart(&mut self) {
        self.window.send(Command::Quit);
        self.running.ended().await;
        (self.running.address, self.running.process) = launch(&self.paths, &self.google, self.keyring.clone()).await;
        self.running.client = Client::new(&self.running.address).unwrap();
        self.window = Window::open(&self.running).await;
    }
    fn sessions(&self) -> Vec<String> {
        self.google.state().sessions.clone()
    }
    /// Told in the background.
    async fn until_sessions(&self, expected: &[&str]) {
        for _ in 0..200 {
            if self.sessions() == expected {
                return;
            }
            sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("{:?} instead of {expected:?}", self.sessions());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_channel_becomes_a_profile() {
    let mut site = Trial::new(Some(Keyring::in_memory())).await;
    assert_eq!(site.ask(ProfileRequest::OpenGoogle).await.unwrap(), json!({ "cancelled": true }));
    site.google.hand_over("1");
    let answer = site.ask(ProfileRequest::OpenGoogle).await.unwrap();
    assert_eq!((&answer["channels"][0]["name"], &answer["channels"][1]["handle"]), (&json!("mira"), &json!("@band")));
    assert!(!answer.to_string().contains(SECRET));
    assert!(site.connect(1, "Local", None).await.unwrap_err().contains("already is"), "and the login goes on waiting");
    site.connect(1, "Band", None).await.unwrap();
    site.window.until("the profile", |window| window.profiles.profiles.len() == 2 && window.profiles.account.is_some()).await;
    assert_eq!(site.window.profiles.account.as_deref(), Some("band (@band)"));
    assert_eq!(site.window.profiles.profiles[1].kind, ProfileKind::Google);
    assert_eq!(site.page("FEmusic_home").await.unwrap(), "FEmusic_home of 7");
    site.post("like/like", json!({ "target": { "videoId": OPEN } })).await.unwrap();
    assert_eq!(site.google.state().likes, 1);
    // A login is good for one profile
    assert!(site.connect(0, "Mira", None).await.unwrap_err().contains("Sign in again"));

    site.restart().await;
    assert_eq!(site.page("FEmusic_library").await.unwrap(), "FEmusic_library of 7");
    let mut files = vec![site.paths.data.clone(), site.paths.cache.clone(), site.paths.config.clone()];
    while let Some(path) = files.pop() {
        if path.is_dir() {
            files.extend(std::fs::read_dir(path).unwrap().map(|entry| entry.unwrap().path()));
        } else {
            let bytes = std::fs::read(&path).unwrap();
            for secret in [SECRET, "@band"] {
                assert!(!bytes.windows(secret.len()).any(|part| part == secret.as_bytes()), "{secret} is in {}", path.display());
            }
        }
    }

    // Deleting ends it, also from another profile
    let id = site.window.profiles.profiles[1].id.clone();
    site.ask(ProfileRequest::Open("local".into())).await.unwrap();
    assert_eq!(site.ask(ProfileRequest::Delete(id)).await.unwrap(), json!({}));
    assert!(site.sessions().is_empty());
    let log = String::from_utf8_lossy(&LOG.lock().unwrap()).into_owned();
    assert!(log.contains("Listening"));
    assert_eq!(log.lines().find(|line| line.contains(SECRET)), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_that_nobody_uses_is_ended() {
    let site = Trial::new(None).await;
    site.google.hand_over("1");
    site.ask(ProfileRequest::OpenGoogle).await.unwrap();
    assert!(site.connect(0, "Mira", None).await.unwrap_err().contains("needs a PIN"));
    site.ask(ProfileRequest::CancelGoogle).await.unwrap();
    site.until_sessions(&[]).await;

    // Giving up closes the window
    site.google.answer("");
    let (opened, ()) = tokio::join!(site.ask(ProfileRequest::OpenGoogle), async {
        sleep(std::time::Duration::from_millis(500)).await;
        assert!(site.ask(ProfileRequest::OpenGoogle).await.unwrap_err().contains("open already"));
        site.ask(ProfileRequest::CancelGoogle).await.unwrap();
    });
    assert_eq!(opened.unwrap(), json!({ "cancelled": true }));

    // When Google can't be told, or the login can't be read, the listener hears of it
    site.google.hand_over("2");
    site.ask(ProfileRequest::OpenGoogle).await.unwrap();
    site.connect(0, "Mira", Some("2580")).await.unwrap();
    site.ask(ProfileRequest::Open("local".into())).await.unwrap();
    let mut window = Window::open(&site.running).await;
    window.until("both", |window| window.profiles.profiles.len() == 2).await;
    let answer = site.ask(ProfileRequest::Delete(window.profiles.profiles[1].id.clone())).await.unwrap();
    assert!(answer["note"].as_str().unwrap().contains("Google may still accept"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ended_login_leaves_what_was_seen() {
    let mut site = Trial::new(Some(Keyring::in_memory())).await;
    site.google.hand_over("1");
    site.ask(ProfileRequest::OpenGoogle).await.unwrap();
    site.connect(0, "Mira", None).await.unwrap();
    site.page("FEmusic_library").await.unwrap();
    site.google.state().sessions.clear();
    assert_eq!(site.page("FEmusic_library").await.unwrap(), "FEmusic_library of mira");
    site.window.until("being told", |window| window.profiles.signed_out && !window.toasts.is_empty()).await;
    assert!(site.window.toasts[0].contains("Google ended your sign-in"));
    let like = json!({ "target": { "videoId": OPEN } });
    assert!(site.post("like/like", like.clone()).await.unwrap_err().contains("signed out"));

    // Only the same account goes on with it
    site.google.hand_over("9");
    assert!(site.ask(ProfileRequest::OpenGoogleAgain).await.unwrap_err().contains("another account"));
    site.until_sessions(&[]).await;
    site.google.hand_over("2");
    site.ask(ProfileRequest::OpenGoogleAgain).await.unwrap();
    site.window.until("being back", |window| !window.profiles.signed_out && window.profiles.account.is_some()).await;
    site.post("like/like", like.clone()).await.unwrap();
    // Again while it works: the old one ends
    site.google.hand_over("3");
    site.ask(ProfileRequest::OpenGoogleAgain).await.unwrap();
    site.until_sessions(&["3"]).await;
    site.post("like/like", like).await.unwrap();

    site.ask(ProfileRequest::SignOut).await.unwrap();
    site.window.until("being signed out", |window| window.profiles.signed_out).await;
    assert!(site.sessions().is_empty());
    assert_eq!(site.page("FEmusic_library").await.unwrap(), "FEmusic_library of mira");
}

#[tokio::test(flavor = "multi_thread")]
async fn songs_use_the_account_when_that_helps() {
    for premium in [false, true] {
        let site = Trial::new(Some(Keyring::in_memory())).await;
        site.google.state().premium = premium;
        site.google.hand_over("1");
        site.ask(ProfileRequest::OpenGoogle).await.unwrap();
        site.connect(0, "Mira", None).await.unwrap();
        let title = async |id: &str| site.post("player", json!({ "videoId": id })).await.unwrap()["videoDetails"]["title"].clone();
        assert_eq!(title(OPEN).await, if premium { "session" } else { "plain" });
        // What the resolver was told to set goes along the next time
        assert_eq!(title(GUARDED).await, "again");

        let watch = WatchEndpoint { video_id: Some(GUARDED.into()), ..WatchEndpoint::default() };
        site.window.send(Command::Load(watch));
        for _ in 0..500 {
            if !site.google.state().history.is_empty() {
                break;
            }
            sleep(std::time::Duration::from_millis(20)).await;
        }
        let history = site.google.state().history.clone();
        assert_eq!(history.len(), 1, "{:?}", site.window.toasts);
        assert!(history[0].contains(GUARDED) && history[0].contains("cpn="));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_needs_no_list_of_channels() {
    let mut site = Trial::new(Some(Keyring::in_memory())).await;
    site.google.state().listless = true;
    site.google.state().stubborn = true;
    site.google.hand_over("1");
    let answer = site.ask(ProfileRequest::OpenGoogle).await.unwrap();
    assert_eq!(answer["channels"][0]["name"], "Mira O.");
    // Google goes on accepting it, which nobody would know otherwise
    let note = site.ask(ProfileRequest::CancelGoogle).await.unwrap();
    assert!(note["note"].as_str().unwrap().contains("Your devices"));
    site.ask(ProfileRequest::OpenGoogle).await.unwrap();
    site.connect(0, "Mira", None).await.unwrap();
    site.window.until("the account", |window| window.profiles.account.as_deref() == Some("Mira O.")).await;
    let photo = |window: &Window| window.profiles.profiles.iter().find_map(|profile| profile.photo.clone());
    site.window.until("the photo", move |window| photo(window).as_deref() == Some("https://photos.example/mira=s256-c")).await;
    assert_eq!(site.page("FEmusic_home").await.unwrap(), "FEmusic_home of mira");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_playlist_is_gone_at_once() {
    let site = Trial::new(Some(Keyring::in_memory())).await;
    site.google.hand_over("1");
    site.ask(ProfileRequest::OpenGoogle).await.unwrap();
    site.connect(0, "Mira", None).await.unwrap();
    let guide = async || site.post("guide", json!({})).await.unwrap().to_string();
    assert!(guide().await.contains("Rainy days"));
    let add = json!({ "playlistId": "PL1", "actions": [{ "action": "ACTION_ADD_VIDEO", "addedVideoId": OPEN }] });
    let refused = site.post("browse/edit_playlist", add).await.unwrap_err();
    assert!(format!("{refused:?}").contains("in the playlist already"), "{refused:?}");
    site.post("playlist/delete", json!({ "playlistId": "PL1" })).await.unwrap();
    assert!(!guide().await.contains("Rainy days"));
}
