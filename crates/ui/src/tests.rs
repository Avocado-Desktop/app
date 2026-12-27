//! The real window against the real background process, which is silent and has a home of its own.
use std::{
    fs,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use avocado_daemon::{
    Options, Site,
    client::Client,
    instance::{Address, Paths},
    protocol::{Command, Component, ComponentState, PackageState, ProfileRequest, StartPage, TaskState},
    serve,
};
use avocado_innertube::{LikeStatus, PageResponse, Renderer, WatchEndpoint};
use avocado_testkit::{
    Catalog,
    google::Google,
    subsonic::{PASSWORD, Subsonic, Traits, USER},
};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, MouseButton, ScrollDelta, TestAppContext, Window, WindowBounds, WindowOptions, point, px,
    size,
    test::{TestEventExt, TestQueryExt, TestWindowExt},
};
use serde::Deserialize;
use tempfile::TempDir;
use tokio::runtime::Runtime;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

use crate::{
    install,
    net::Api,
    state::{Place, Router, stores},
    view::Shell,
};

const PATIENCE: Duration = Duration::from_secs(20);

struct Session<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    paths: Paths,
    // Dropped in this order: the process ends before its home goes
    runtime: Runtime,
    _home: TempDir,
}
impl<'a> Session<'a> {
    async fn start(cx: &'a mut TestAppContext) -> Self {
        let options = Options { server: Some(Arc::new(Catalog::new())), ..Options::default() };
        let mut session = Self::start_with(options, Runtime::new().unwrap(), cx).await;
        session.until("the home page", |window, _| shows(window, "Play Kettle"));
        session
    }
    async fn start_with(options: Options, runtime: Runtime, cx: &'a mut TestAppContext) -> Self {
        cx.background_executor.allow_parking();
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::inside(home.path());
        fs::create_dir_all(&paths.config).unwrap();
        fs::write(paths.config.join("settings.json"), r#"{ "muted": true }"#).unwrap();
        runtime.spawn({
            let paths = paths.clone();
            async move { serve(&paths, Options { headless: true, ..options }).await }
        });
        let window = Self::open(&paths, &runtime, cx).await;
        Self { cx, window, paths, runtime, _home: home }
    }
    async fn open(paths: &Paths, runtime: &Runtime, cx: &mut TestAppContext) -> AnyWindowHandle {
        let started = Instant::now();
        let address = loop {
            if let Some(address) = Address::read(paths) {
                break address;
            }
            assert!(started.elapsed() < PATIENCE, "the background process did not start");
            thread::sleep(Duration::from_millis(10));
        };
        let api = Api::new(Client::new(&address).unwrap(), runtime.handle().clone()).unwrap();
        let prefs = paths.config.join("window.json");
        let opening = cx.update(|cx| {
            let restored = api.welcome();
            install(api, prefs, &restored, cx);
            cx.set_reduce_motion(true);
            let bounds = Bounds::new(Default::default(), size(px(1440.), px(900.)));
            let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
            gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Shell::new(restored, window, cx)))
        });
        opening.await.unwrap().0
    }
    /// Closes the window and opens another one.
    async fn reopen(&mut self) {
        let api = self.on_window(|window, cx| {
            window.remove_window();
            stores(cx).api.clone()
        });
        api.remember_at_last();
        self.window = Self::open(&self.paths, &self.runtime, self.cx).await;
    }

    fn on_window<T>(&mut self, act: impl FnOnce(&mut Window, &mut App) -> T) -> T {
        let result = self.cx.update_window(self.window, |_, window, cx| act(window, cx)).unwrap();
        self.cx.run_until_parked();
        result
    }
    /// Answers come from other threads, in real time.
    #[track_caller]
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Window, &mut App) -> bool) {
        let started = Instant::now();
        loop {
            self.cx.run_until_parked();
            let done = self.on_window(|window, cx| {
                window.render_frame(cx);
                done(window, cx)
            });
            if done {
                return;
            }
            if started.elapsed() > PATIENCE {
                let labels = self.on_window(|window, _| {
                    let elements = window.elements().into_iter().filter(|element| element.visible());
                    elements.filter_map(|element| element.label().map(str::to_owned)).collect::<Vec<_>>()
                });
                panic!("waited in vain for {what}; there are {labels:?}");
            }
            let step = Duration::from_millis(10);
            thread::sleep(step);
            // Timers have a clock of their own here
            self.cx.background_executor.advance_clock(step);
        }
    }
    #[track_caller]
    fn click(&mut self, label: &str) {
        self.until(label, |window, _| shows(window, label));
        self.on_window(|window, cx| {
            let at = window.find_all_by_label(label)[0].bounds().center();
            window.pointer_move(at, None, cx);
            window.pointer_down(at, MouseButton::Left, cx);
            window.pointer_up(at, MouseButton::Left, cx);
        });
    }
    fn press(&mut self, key: &str) {
        self.on_window(|window, cx| window.press(key, cx));
    }
    fn write(&mut self, text: &str) {
        self.on_window(|window, cx| window.input(text, cx));
    }
    fn queue(&mut self) -> Vec<String> {
        self.on_window(|_, cx| queue(cx))
    }
}
fn shows(window: &mut Window, label: &str) -> bool {
    window.find_all_by_label(label).first().is_some_and(|found| found.visible())
}
fn queue(cx: &App) -> Vec<String> {
    stores(cx).player.read(cx).queue().iter().map(|item| item.song.title.plain()).collect()
}

#[gpui_kit::test]
async fn plays_a_song(cx: &mut TestAppContext) {
    let mut session = Session::start(cx).await;
    session.click("Play Kettle");
    session.until("sound", |_, cx| {
        let player = stores(cx).player.read(cx);
        player.is_playing() && player.current().is_some_and(|item| item.song.title.plain() == "Kettle")
    });
    // Its own station follows
    assert!(session.queue().len() > 1);
    session.click("Pause");
    session.until("silence", |_, cx| !stores(cx).player.read(cx).is_playing());
}

#[gpui_kit::test]
async fn changes_how_it_plays(cx: &mut TestAppContext) {
    fn status(cx: &App) -> avocado_daemon::protocol::Status {
        stores(cx).player.read(cx).status().clone()
    }
    let mut session = Session::start(cx).await;
    session.click("Play Kettle");
    session.until("a queue", |_, cx| queue(cx).len() > 5);
    let order = session.queue();
    session.click("Shuffle off");
    session.until("shuffle", |window, cx| status(cx).shuffle && queue(cx) != order && shows(window, "Shuffle on"));
    session.press("s");
    session.until("the old order", |_, cx| !status(cx).shuffle && queue(cx) == order);

    session.click("Playback speed");
    session.click("1.5×");
    session.until("speed", |_, cx| status(cx).speed == 1.5);
    session.press(">");
    session.until("more speed", |_, cx| status(cx).speed == 1.75);
    session.press("x");
    session.until("the stop", |_, cx| status(cx).stopped && !status(cx).playing);

    let before = session.on_window(|window, _| window.is_fullscreen());
    session.press("f");
    assert_ne!(session.on_window(|window, _| window.is_fullscreen()), before);
}

#[gpui_kit::test]
async fn lyrics_follow_the_song(cx: &mut TestAppContext) {
    let mut session = Session::start(cx).await;
    session.click("Play Kettle");
    session.click("Lyrics");
    let page = serde_json::json!({ "browseId": "MPLYt_11rw0k3i5h9" });
    let page = Catalog::new().respond("browse", page.as_object().unwrap(), "").unwrap();
    let page = PageResponse::deserialize(page).unwrap();
    let Some(Renderer::ElementRenderer(element)) = &page.contents else { panic!("{page:?}") };
    let lines = &element.lyrics().unwrap().timed_lyrics_data;
    let is_current = |window: &mut Window, line: usize| window.find_all_by_label(lines[line].words())[0].selected() == Some(true);

    session.click(lines[1].words());
    session.until("the clicked line", |window, _| is_current(window, 1));
    let next = lines[2].start().unwrap();
    session.on_window(|_, cx| stores(cx).player.clone().update(cx, |player, cx| player.seek(next - 0.5, cx)));
    assert!(session.on_window(|window, _| is_current(window, 1)));
    session.until("the next line", |window, _| is_current(window, 2));
    assert!(session.on_window(|_, cx| stores(cx).player.read(cx).position()) >= next);
}

#[gpui_kit::test]
async fn shows_the_video_of_a_song(cx: &mut TestAppContext) {
    let mut session = Session::start(cx).await;
    session.click("Play Kettle");
    let video = |cx: &App| stores(cx).player.read(cx).status().video;
    let is_on = |cx: &App| stores(cx).player.read(cx).preferences().video;
    session.until("that it has one", |window, cx| video(cx).is_some() && shows(window, "Video"));
    assert!(!session.on_window(|window, cx| is_on(cx) || shows(window, "Moving picture")));
    session.click("Video");
    session.until("the video", |window, _| shows(window, "Moving picture"));
    let position = |cx: &App| stores(cx).player.read(cx).position();
    session.on_window(|_, cx| stores(cx).player.clone().update(cx, |player, cx| player.seek(12., cx)));
    session.until("a place further on", |window, cx| position(cx) > 12.2 && shows(window, "Moving picture"));

    // Only for that song
    assert!(!session.on_window(|_, cx| is_on(cx)));
    let next = |window: &mut Window, cx: &mut App| {
        let player = stores(cx).player.read(cx);
        !player.is_waiting() && player.status().video.is_none() && !shows(window, "Moving picture")
    };
    session.on_window(|_, cx| crate::actions::send(Command::Next, cx));
    session.until("the next song", next);
    session.click("Video");
    session.on_window(|_, cx| crate::actions::send(Command::Previous, cx));
    session.until("the cover again", |window, cx| video(cx).is_some() && shows(window, "Video") && !shows(window, "Moving picture"));

    // The settings are for all, unless the switch says otherwise
    session.on_window(|_, cx| crate::actions::send(Command::Prefer(avocado_daemon::protocol::Preference::Video(true)), cx));
    session.until("the video of its own accord", |window, _| shows(window, "Moving picture"));
    session.click("Video");
    session.until("only the cover", |window, cx| is_on(cx) && !shows(window, "Moving picture"));
    session.on_window(|_, cx| crate::actions::send(Command::Next, cx));
    session.until("the next song", next);
    session.on_window(|_, cx| crate::actions::send(Command::Previous, cx));
    session.until("the video again", |window, _| shows(window, "Moving picture"));
    let broken = WatchEndpoint { video_id: Some("celmu9a2zqz".into()), ..Default::default() };
    session.on_window(|_, cx| crate::actions::send(Command::Load(broken), cx));
    session.until("an explanation, and the sound", |window, cx| {
        shows(window, "The video couldn’t be loaded.") && !shows(window, "Moving picture") && stores(cx).player.read(cx).is_playing()
    });
    session.click("Video");
    session.until("no explanation", |window, _| !shows(window, "The video couldn’t be loaded."));
}

#[gpui_kit::test]
async fn searches(cx: &mut TestAppContext) {
    let mut session = Session::start(cx).await;
    session.press("/");
    session.write("kettle");
    session.press("enter");
    session.until("results", |window, cx| stores(cx).router.read(cx).place().is_search() && shows(window, "Songs"));
    // Letters are shortcuts again, not text
    session.press("g");
    session.press("h");
    session.until("the home page", |window, cx| stores(cx).router.read(cx).place().is_home() && shows(window, "Play Kettle"));
}

#[gpui_kit::test]
async fn reorders_the_queue(cx: &mut TestAppContext) {
    let mut session = Session::start(cx).await;
    session.click("Play Kettle");
    session.until("a queue", |_, cx| queue(cx).len() > 5);
    let mut expected = session.queue();
    let (moved, target) = (expected[1].clone(), expected[3].clone());
    session.until("the queue's rows", |window, _| shows(window, &moved) && shows(window, &target));
    session.on_window(|window, cx| {
        let (from, to) = (window.find_all_by_label(&moved)[0].bounds(), window.find_all_by_label(&target)[0].bounds());
        window.drag(from.center(), point(to.center().x, to.bottom() - px(8.)), cx);
    });
    let song = expected.remove(1);
    expected.insert(3, song);
    session.until("the new order", |_, cx| queue(cx) == expected);
}

#[gpui_kit::test]
async fn likes_the_current_song(cx: &mut TestAppContext) {
    let mut session = Session::start(cx).await;
    session.click("Play Kettle");
    session.until("a song", |_, cx| stores(cx).player.read(cx).current().is_some());
    session.press("+");
    session.until("the like", |_, cx| {
        let stores = stores(cx);
        let song = stores.player.read(cx).current().map(|item| item.song.video_id.clone());
        stores.library.read(cx).rating(song.as_deref()) == Some(LikeStatus::Like)
    });
    // The background process has kept it
    session.on_window(|_, cx| stores(cx).router.clone().update(cx, |router, cx| router.go(Place::playlist("LM"), cx)));
    session.until("Liked Music", |window, _| !shows(window, "Focus") && shows(window, "Kettle, Mira Okonedo, Warm Side of the Glass"));
}

#[gpui_kit::test]
async fn creates_a_playlist(cx: &mut TestAppContext) {
    let mut session = Session::start(cx).await;
    session.click("New playlist");
    session.until("the dialog", |window, _| shows(window, "Create"));
    // Nothing to call it yet
    session.press("enter");
    assert!(session.on_window(|window, _| shows(window, "Create")));
    session.write("Night bus");
    session.press("enter");
    session.until("its page", |window, cx| {
        stores(cx).router.read(cx).place().playlist_id().is_some() && shows(window, "Night bus") && shows(window, "Edit")
    });
}

#[gpui_kit::test]
async fn manages_components(cx: &mut TestAppContext) {
    let runtime = Runtime::new().unwrap();
    let site = runtime.block_on(async {
        let site = MockServer::start().await;
        let missing = serde_json::json!({ "url": format!("{}/missing.zip", site.uri()), "sha256": "00", "size": 1, "program": "tool" });
        let platform = format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS);
        let manifest = serde_json::json!({ "trial": { "videoId": "trial" }, "resolvers": [], "tools": [
            { "id": "tool", "name": "Hammer", "purpose": "Hits things", "version": "1", "downloads": { platform: missing } },
        ] });
        Mock::given(path("/manifest")).respond_with(ResponseTemplate::new(200).set_body_json(manifest)).mount(&site).await;
        site
    });
    let checks = |session: &Session| {
        let requests = session.runtime.block_on(site.received_requests()).unwrap();
        requests.iter().filter(|request| request.url.path() == "/manifest").count()
    };
    let options =
        Options { server: Some(Arc::new(Catalog::new())), components: Some(format!("{}/manifest", site.uri())), ..Options::default() };
    let mut session = Session::start_with(options, runtime, cx).await;
    session.click("Settings");
    session.click("Components");
    // Why it isn't there, and a way out
    session.until("the failure", |window, cx| {
        let state = stores(cx).components.read(cx).state();
        !state.checking
            && matches!(state.components[..], [Component { state: ComponentState::Failed(_), .. }])
            && shows(window, "Try again")
    });
    assert!(session.on_window(|_, cx| stores(cx).components.read(cx).state().components[0].is_dependency));
    let before = checks(&session);
    session.click("Check for updates");
    session.until("another check", |_, cx| !stores(cx).components.read(cx).state().checking);
    let started = Instant::now();
    while checks(&session) == before {
        assert!(started.elapsed() < PATIENCE, "nothing was checked");
        thread::sleep(Duration::from_millis(10));
    }
    session.click("Update automatically");
    session.until("the switch", |_, cx| !stores(cx).components.read(cx).state().automatic);
    session.press("escape");
    session.until("the window", |window, _| !shows(window, "Check for updates"));
    session.press("ctrl-,");
    session.until("the dialog", |window, _| shows(window, "Search settings"));
}

#[gpui_kit::test]
async fn offers_updates_of_an_appimage(cx: &mut TestAppContext) {
    let mut session = Session::start(cx).await;
    let tell = |session: &mut Session, state: PackageState| {
        session.on_window(move |_, cx| stores(cx).package.clone().update(cx, |package, cx| package.receive(&state, cx)));
    };
    session.click("Settings");
    session.until("the settings", |window, _| shows(window, "Starting page"));
    assert!(session.on_window(|window, _| !shows(window, "Check for updates") && !shows(window, "Show in the app menu")));

    let known = PackageState { used: true, version: "1.0.0".into(), automatic: true, checked: Some(0), ..PackageState::default() };
    tell(&mut session, known.clone());
    session.until("the switch", |window, _| shows(window, "Show in the app menu"));
    session.click("About");
    session.until("the version", |window, _| shows(window, "Check for updates") && shows(window, "Update Avocado automatically"));
    tell(&mut session, PackageState { checking: true, downloading: Some(40), ..known.clone() });
    session.until("the download", |window, _| shows(window, "Download of the new version"));
    tell(&mut session, PackageState { ready: Some("1.1.0".into()), previous: Some("0.9.0".into()), ..known });
    session.until("the choice", |window, _| shows(window, "Restart to update") && shows(window, "Restart with 0.9.0"));
    assert!(session.on_window(|window, _| !shows(window, "Check for updates")));
}

#[gpui_kit::test]
async fn changes_settings(cx: &mut TestAppContext) {
    let mut session = Session::start(cx).await;
    session.click("Settings");
    session.click("Keep playing when the window closes");
    session.until("the switch", |_, cx| !stores(cx).player.read(cx).preferences().keep_playing);
    session.click("Playback");
    session.until("the other section", |window, _| !shows(window, "Resume the last queue") && shows(window, "Autoplay"));
    session.click("Even out loudness");
    session.until("the switch", |_, cx| !stores(cx).player.read(cx).preferences().even_loudness);
    session.click("Prefer video playback");
    session.until("the switch", |_, cx| stores(cx).player.read(cx).preferences().video);

    // Finds what is in any section
    session.click("Search settings");
    session.write("QUEUE");
    session.until("the results", |window, _| {
        shows(window, "Resume the last queue") && shows(window, "Autoplay") && !shows(window, "Even out loudness")
    });
    // Which leaves the search
    session.click("General");
    session.until("the section", |window, _| shows(window, "Song notifications") && !shows(window, "Autoplay"));

    session.click("Starting page");
    session.press("down");
    session.press("enter");
    session.until("the choice", |_, cx| stores(cx).player.read(cx).preferences().start == StartPage::Explore);
    session.click("Storage");
    session.until("what is there", |window, _| shows(window, "Cache limit") && shows(window, "Clear cache"));
    session.click("Cache limit");
    session.press("up");
    session.press("enter");
    session.until("the limit", |_, cx| stores(cx).player.read(cx).preferences().cache_limit == 500);
    session.click("Close settings");
    session.until("the window", |window, _| !shows(window, "Search settings"));
}

#[gpui_kit::test]
async fn a_new_window_goes_on_where_the_last_one_was(cx: &mut TestAppContext) {
    fn router(cx: &App) -> Router {
        stores(cx).router.read(cx).clone()
    }
    fn top(window: &mut Window, label: &str) -> Option<f32> {
        window.find_all_by_label(label).first().filter(|found| found.visible()).map(|found| found.bounds().origin.y.as_f32())
    }
    let mut session = Session::start(cx).await;
    session.click("Play Kettle");
    session.click("Lyrics");
    session.press("escape");
    // Down the home page, past what it came with
    session.until("the end of the home page", |window, cx| {
        window.scroll("page", ScrollDelta::Pixels(point(px(0.), px(-700.))), cx);
        window.render_frame(cx);
        stores(cx).api.position().is_some_and(|position| position.pages[0].line.is_some_and(|(block, _)| block >= 8))
    });
    let seen = session.on_window(|window, cx| {
        window.render_frame(cx);
        let elements = window.elements().into_iter().filter(|element| element.visible());
        let songs = elements.filter_map(|element| element.label().filter(|label| label.starts_with("Play ")).map(str::to_owned));
        songs.collect::<Vec<_>>()
    });
    let seen: Vec<_> = seen.into_iter().map(|label| (session.on_window(|window, _| top(window, &label)), label)).collect();
    assert!(!seen.is_empty());
    session.press("/");
    session.write("ket");
    let before = session.on_window(|_, cx| router(cx));

    session.reopen().await;
    // At once, without asking for anything
    session.on_window(|window, cx| {
        window.render_frame(cx);
        assert_eq!(router(cx), before);
        for (y, label) in &seen {
            assert_eq!(top(window, label), *y, "{label}");
        }
        assert_eq!(stores(cx).api.position().unwrap().search, "ket");
        assert_eq!(stores(cx).api.position().unwrap().tab, "Lyrics");
    });
    session.until("the song", |_, cx| stores(cx).player.read(cx).is_playing());

    // Elsewhere, with the player page open, and back from there
    session.on_window(|_, cx| crate::actions::go(Place::Search { query: "kettle".into(), params: None }, cx));
    session.until("results", |window, _| shows(window, "Songs"));
    session.on_window(|_, cx| stores(cx).router.clone().update(cx, |router, cx| router.watch(cx)));
    session.reopen().await;
    assert!(session.on_window(|_, cx| router(cx).watching() && router(cx).place().is_search()));
    session.until("the selected tab", |window, _| window.find_all_by_label("Lyrics").iter().any(|tab| tab.selected() == Some(true)));
    session.on_window(|_, cx| stores(cx).router.clone().update(cx, |router, cx| router.back(cx)));
    session.until("results", |window, _| shows(window, "Songs"));
    session.on_window(|_, cx| stores(cx).router.clone().update(cx, |router, cx| router.back(cx)));
    session.until("the home page, scrolled", |window, _| seen.iter().all(|(y, label)| top(window, label) == *y));
}

#[gpui_kit::test]
async fn profiles_come_and_go(cx: &mut TestAppContext) {
    fn liked(cx: &App) -> bool {
        !stores(cx).library.read(cx).ratings().is_empty()
    }
    let mut session = Session::start(cx).await;
    session.click("Play Kettle");
    session.until("a song", |_, cx| stores(cx).player.read(cx).is_playing());
    session.press("+");
    session.until("the like", |_, cx| liked(cx));
    session.press("/");
    session.write("ket");

    session.click("Profile: Local");
    session.click("Add profile…");
    session.click("Add");
    session.until("what is missing", |window, _| shows(window, "Enter a name."));
    session.click("Name");
    session.write("Kid");
    session.press("enter");
    session.until("an empty profile", |window, cx| shows(window, "Profile: Kid") && shows(window, "Play Kettle") && queue(cx).is_empty());
    session.on_window(|_, cx| {
        assert!(!liked(cx) && !stores(cx).router.read(cx).can_go_back());
        assert_eq!(stores(cx).api.position().unwrap().search, "");
    });

    // A PIN, which it takes twice
    session.click("Profile: Kid");
    session.click("Manage profiles…");
    session.click("Set PIN…");
    session.click("New PIN");
    session.write("2580");
    session.click("Repeat new PIN");
    session.write("2508");
    session.press("enter");
    session.until("the difference", |window, _| shows(window, "The two PINs are different."));
    session.press("backspace");
    session.press("backspace");
    session.write("80");
    session.press("enter");
    session.until("the PIN", |window, cx| {
        stores(cx).profiles.read(cx).current().is_some_and(|profile| profile.has_pin) && !shows(window, "New PIN")
    });

    session.click("Play Kettle");
    session.until("a song", |_, cx| stores(cx).player.read(cx).is_playing());
    session.on_window(|_, cx| crate::actions::go(Place::playlist("LM"), cx));
    session.until("Liked Music", |_, cx| !stores(cx).router.read(cx).place().is_home());
    session.click("Profile: Kid");
    session.click("Lock now");
    session.until("the lock", |window, _| shows(window, "Unlock") && shows(window, "Pause") && !shows(window, "Settings"));
    // Neither do keys get past it
    session.press("ctrl-,");
    assert!(session.on_window(|window, _| !shows(window, "Search settings")));
    session.write("0000");
    session.press("enter");
    session.until("the refusal", |window, _| shows(window, "That PIN is wrong."));
    session.write("2580");
    session.press("enter");
    session
        .until("the same place", |window, cx| shows(window, "Settings") && stores(cx).router.read(cx).place().playlist_id() == Some("LM"));
    assert!(session.on_window(|_, cx| stores(cx).player.read(cx).is_playing()));

    // A new window is covered too, and another profile isn't
    session.click("Profile: Kid");
    session.click("Lock now");
    session.until("the lock", |window, _| shows(window, "Unlock"));
    session.reopen().await;
    session.until("the lock", |window, _| shows(window, "Unlock") && !shows(window, "Settings"));
    session.click("Open Local");
    session.until("the first profile", |window, cx| shows(window, "Profile: Local") && shows(window, "Play Kettle") && queue(cx).len() > 5);

    session.click("Profile: Local");
    session.click("Manage profiles…");
    session.click("More about Kid");
    session.click("Delete…");
    session.click("Delete");
    session.until("only one", |_, cx| stores(cx).profiles.read(cx).all().len() == 1);
}

#[gpui_kit::test]
async fn shows_what_goes_on_in_the_background(cx: &mut TestAppContext) {
    let mut session = Session::start(cx).await;
    let library = serde_json::json!({ "likes": [{ "id": "gone" }] });
    let file = serde_json::json!({ "avocado": 1, "server": "catalog", "name": "Old", "library": library });
    let answer = session.on_window(|_, cx| stores(cx).api.profiles(ProfileRequest::Import(file)));
    session.runtime.block_on(answer).unwrap();
    session.click("Background tasks: some failed");
    session.click("Details");
    session.until("a way out", |window, _| shows(window, "Try again Getting song details") && shows(window, "Hide details"));
    session.click("Clear finished");
    session.until("nothing", |window, cx| stores(cx).tasks.read(cx).all().is_empty() && !shows(window, "Background tasks: some failed"));
}

#[gpui_kit::test]
async fn a_profile_on_a_music_server(cx: &mut TestAppContext) {
    let mut session = Session::start(cx).await;
    let ldap = Traits { needs_password: true, ..Traits::default() };
    let server = session.runtime.block_on(Subsonic::start(([0, 0, 0, 0], 0).into(), ldap));
    session.click("Profile: Local");
    session.click("Add profile…");
    session.click("Your music server");
    for (field, text) in [("Name", "Home"), ("User name", USER), ("Password", "wrong"), ("New PIN", "2580"), ("Repeat new PIN", "2580")] {
        session.click(field);
        session.write(text);
    }
    session.press("enter");
    session.until("what is missing", |window, _| shows(window, "Enter the address of your server."));
    session.click("Server address");
    // Not this computer, as far as an address tells
    session.write(&server.address);
    session.click("Add");
    let warning = "The connection to this server isn’t encrypted. Others in the network could read your password.";
    session.until("the warning", |window, _| shows(window, warning));
    // It is about that login only
    session.click("Password");
    for _ in 0.."wrong".len() {
        session.press("backspace");
    }
    session.write(PASSWORD);
    session.until("a new question", |window, _| !shows(window, warning) && shows(window, "Add"));
    session.press("enter");
    session.click("Send anyway");
    session.until("its music", |window, _| shows(window, "Profile: Home") && shows(window, "Play Lobby Music"));
    session.until("its playlists", |window, _| shows(window, "House party"));

    for song in 0..4 {
        let body = serde_json::json!({ "target": { "videoId": Subsonic::song(song) } });
        let answer = session.on_window(|_, cx| stores(cx).api.post::<serde_json::Value>("like/dislike", body));
        session.runtime.block_on(answer).unwrap();
    }
    session.click("Profile: Home");
    session.click("Manage profiles…");
    session.click("Search settings");
    session.write("1 star");
    session.until("only that", |window, _| !shows(window, "More about Home"));
    session.click("Use 1 star for dislikes");
    session.click("Rate songs");
    session.until("the ratings", |_, cx| {
        let tasks = stores(cx).tasks.read(cx).all();
        tasks.iter().any(|task| task.title.contains("1 star") && task.state == TaskState::Done && task.done == 4)
    });
    assert_eq!(server.deeds().ratings.len(), 4);
}

#[gpui_kit::test]
async fn a_profile_with_a_google_account(cx: &mut TestAppContext) {
    let runtime = Runtime::new().unwrap();
    let google = runtime.block_on(Google::start());
    let options = Options {
        server: Some(Arc::new(Catalog::new())),
        components: Some(google.components()),
        google: Some(Site { music: google.address(), renewal: google.renewal() }),
        ..Options::default()
    };
    let mut session = Session::start_with(options, runtime, cx).await;
    session.until("the home page", |window, _| shows(window, "Play Kettle"));
    session.click("Profile: Local");
    session.click("Add profile…");
    session.click("Google account");
    // The window is closed without signing in, and nothing has changed
    session.click("Sign in with Google…");
    session.until("another try", |window, _| shows(window, "Sign in with Google…"));
    google.hand_over("1");
    session.click("Sign in with Google…");
    session.until("the channels", |window, _| shows(window, "band (@band)"));
    session.click("band (@band)");
    for field in ["New PIN", "Repeat new PIN"] {
        session.click(field);
        session.write("2580");
    }
    // Named like the channel
    session.click("Add");
    session.until("the profile", |window, cx| {
        shows(window, "Profile: band") && stores(cx).profiles.read(cx).account() == Some("band (@band)")
    });

    // A filter changes the list, and stays there itself
    session.until("the filter", |window, _| shows(window, "Party"));
    session.click("Party");
    session.until("the other list", |window, _| shows(window, "Loud, ") && !shows(window, "Rain on Home, ") && shows(window, "Party"));
    session.on_window(|_, cx| stores(cx).library.clone().update(cx, |_, cx| cx.emit(crate::state::LibraryEvent::PlaylistDeleted)));

    // Another order leaves the header of a playlist, and one menu
    session.on_window(|_, cx| crate::actions::go(Place::browse("VLsorted"), cx));
    session.until("the playlist", |window, _| shows(window, "In the header") && shows(window, "First song"));
    session.click("Sort");
    session.click("Newest");
    session.until("the other order", |window, _| shows(window, "Last song") && shows(window, "In the header"));
    assert_eq!(session.on_window(|window, _| window.find_all_by_label("Sort").len()), 1);

    // The filters and the list of a podcast come apart
    session.on_window(|_, cx| crate::actions::go(Place::browse("MPSPshow"), cx));
    session.until("the podcast", |window, _| shows(window, "Episode 9"));
    session.click("Latest");
    session.click("Oldest");
    session.until("the first episode", |window, _| {
        shows(window, "Episode 1") && shows(window, "Oldest") && !shows(window, "Episode 9") && !shows(window, "Latest")
    });

    // Credits aren't a page
    let visit = session.on_window(|_, cx| stores(cx).router.read(cx).visit());
    let closes = session.on_window(|window, _| window.find_all_by_label("Close").len());
    session.on_window(|window, cx| {
        let credits = serde_json::from_value(serde_json::json!({ "browseEndpoint": { "browseId": "MPTCsong" } })).unwrap();
        crate::actions::dispatch(&credits, None, window, cx);
    });
    // The window has one of its own
    session.until("the credits", |window, _| window.find_all_by_label("Close").len() == closes + 1);
    session.press("escape");
    session.until("the page", |window, _| window.find_all_by_label("Close").len() == closes);
    assert_eq!(session.on_window(|_, cx| stores(cx).router.read(cx).visit()), visit);
    session.on_window(|_, cx| crate::actions::go(Place::home(), cx));

    // YouTube goes on listing a deleted playlist, and it is on the page that is open
    session.until("the playlist", |window, _| shows(window, "Rain on Home, "));
    session.on_window(|_, cx| crate::actions::write("playlist/delete", serde_json::json!({ "playlistId": "PL1" }), "Playlist deleted", cx));
    session.until("its end", |window, _| !shows(window, "Rain on Home, "));

    session.click("Profile: band");
    session.click("Manage profiles…");
    session.click("Sign out");
    session.until("being signed out", |window, _| shows(window, "Sign in again…"));
    assert!(google.state().sessions.is_empty());
    google.hand_over("2");
    session.click("Sign in again…");
    session.click("Sign in with Google…");
    session.until("being back", |_, cx| !stores(cx).profiles.read(cx).is_signed_out());

    // A login that nobody uses doesn't stay
    google.hand_over("3");
    session.press("escape");
    session.click("Profile: band");
    session.click("Add profile…");
    session.click("Google account");
    session.click("Sign in with Google…");
    session.until("the channels", |window, _| shows(window, "mira (@mira)"));
    session.click("Cancel");
    session.until("its end", |_, _| google.state().sessions == ["2"]);
}

#[gpui_kit::test]
async fn questions_of_youtube_music_are_asked(cx: &mut TestAppContext) {
    let mut session = Session::start(cx).await;
    session.until("the home page", |window, _| shows(window, "Play Kettle"));
    let question = |endpoint: serde_json::Value| -> avocado_innertube::Endpoint {
        let question = serde_json::json!({ "confirmDialogEndpoint": { "content": { "confirmDialogRenderer": {
            "title": { "runs": [{ "text": "Leave?" }] },
            "dialogMessages": [{ "runs": [{ "text": "This page goes away." }] }],
            "confirmButton": { "buttonRenderer": { "text": { "runs": [{ "text": "Leave it" }] }, "serviceEndpoint": endpoint } },
        } } } });
        serde_json::from_value(question).unwrap()
    };
    let leave = question(serde_json::json!({ "browseEndpoint": { "browseId": "FEmusic_explore" } }));
    session.on_window(|window, cx| crate::actions::dispatch(&leave, None, window, cx));
    session.click("Leave it");
    session.until("the other page", |_, cx| stores(cx).router.read(cx).place() == &Place::browse(crate::state::EXPLORE));
    // The app asks about playlists by itself, and once is enough
    let delete = question(serde_json::json!({ "deletePlaylistEndpoint": { "playlistId": "PL1" } }));
    session.on_window(|window, cx| crate::actions::dispatch(&delete, None, window, cx));
    session.until("the question", |window, _| shows(window, "Delete") && !shows(window, "Leave it"));
}
