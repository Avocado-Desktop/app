//! A profile whose library is on an OpenSubsonic server.
mod common;

use std::{
    io::Write,
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};

use avocado_daemon::{
    Keyring,
    protocol::{Color, Command, Cover, NewLogin, Pin, Preference, ProfileKind, ProfileRequest, Storage, TaskCommand, TaskKind, TaskState},
};
use avocado_innertube::WatchEndpoint;
use avocado_testkit::{
    Catalog,
    subsonic::{KEY, ODD_SONG, PASSWORD, Subsonic, Traits, USER},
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
    server: Subsonic,
    running: Running,
    window: Window,
}
fn login(server: &Subsonic, is_key: bool) -> NewLogin {
    let secret = Pin(if is_key { KEY } else { PASSWORD }.into());
    NewLogin { address: server.address.clone(), user: if is_key { "" } else { USER }.into(), secret, is_key }
}
fn connect(login: NewLogin, pin: Option<&str>) -> ProfileRequest {
    let pin = pin.map(|pin| Pin(pin.into()));
    ProfileRequest::Connect { name: "Home server".into(), color: Color::Blue, login, pin, anyway: false }
}
impl Trial {
    async fn new(traits: Traits, is_key: bool) -> Self {
        LazyLock::force(&LOG);
        let server = Subsonic::start(([127, 0, 0, 1], 0).into(), traits).await;
        let running = start_with_keyring(Some(Arc::new(Catalog::new())), Some(Keyring::in_memory())).await;
        let mut window = Window::open(&running).await;
        assert_eq!(running.client.profiles(&connect(login(&server, is_key), None)).await.unwrap(), json!({}));
        window.until("the new profile", |window| window.profiles.account.is_some()).await;
        let is_copied = |window: &Window| window.tasks.iter().any(|task| task.kind == TaskKind::Library && task.state == TaskState::Done);
        window.until("the copy", is_copied).await;
        Self { server, running, window }
    }
    async fn post(&self, endpoint: &str, body: Value) -> Value {
        self.running.client.post(endpoint, body).await.unwrap_or_else(|error| panic!("{endpoint}: {error}"))
    }
    async fn browse(&self, id: &str) -> String {
        self.post("browse", json!({ "browseId": id })).await.to_string()
    }
    async fn until(&self, what: &str, done: impl Fn(&Subsonic) -> bool) {
        for _ in 0..500 {
            if done(&self.server) {
                return;
            }
            sleep(Duration::from_millis(20)).await;
        }
        panic!("never happened: {what}");
    }
}
/// All values of a field, wherever it is.
fn all<'a>(node: &'a Value, name: &str, found: &mut Vec<&'a str>) {
    match node {
        Value::Array(items) => items.iter().for_each(|item| all(item, name, found)),
        Value::Object(fields) => {
            found.extend(fields.get(name).and_then(Value::as_str));
            fields.values().for_each(|value| all(value, name, found));
        }
        _ => {}
    }
}
fn ids(page: &Value, name: &str, prefix: &str) -> Vec<String> {
    let mut found = vec![];
    all(page, name, &mut found);
    let mut ids: Vec<String> = vec![];
    for id in found.into_iter().filter(|id| id.starts_with(prefix)) {
        if !ids.iter().any(|known| known == id) {
            ids.push(id.into());
        }
    }
    ids
}

#[tokio::test(flavor = "multi_thread")]
async fn everything_on_the_server_can_be_found() {
    let trial = Trial::new(Traits::default(), false).await;
    assert_eq!(trial.window.profiles.account.as_deref(), Some(format!("{USER} on {}", &trial.server.address[7..]).as_str()));
    let home = trial.post("browse", json!({ "browseId": "FEmusic_home" })).await;
    assert!(home.to_string().contains("Recently added"));
    let albums = ids(&home, "browseId", "MPREb_");
    let album = trial.post("browse", json!({ "browseId": albums[0] })).await;
    let songs = ids(&album, "videoId", "");
    assert!(songs.len() > 3);
    let artist = ids(&album, "browseId", "UC").remove(0);
    let artist = trial.browse(&artist).await;
    assert!(artist.contains("Top songs") && artist.contains("About") && artist.contains("Fans might also like"));
    assert!(!artist.contains("href") && !artist.contains("shareEntityEndpoint"));

    let found = trial.post("search", json!({ "query": "night porters" })).await.to_string();
    assert!(found.contains("The Night Porters") && found.contains("Top result") || found.contains("musicCardShelfRenderer"));
    assert!(trial.post("search", json!({ "query": "party" })).await.to_string().contains("House party"));
    assert!(trial.post("search", json!({ "query": "zzz" })).await.to_string().contains("No results"));
    assert!(trial.post("music/get_search_suggestions", json!({ "input": "ni" })).await.to_string().contains("bold"));

    let explore = trial.post("browse", json!({ "browseId": "FEmusic_explore" })).await;
    let mut genre = vec![];
    all(&explore, "params", &mut genre);
    let genre = trial.post("browse", json!({ "browseId": "FEmusic_moods_and_genres_category", "params": genre[0] })).await;
    assert!(!ids(&genre, "videoId", "").is_empty());

    // Lists: an album, somebody's playlist, and the artist's songs
    for list in [ids(&album, "playlistId", "OLAK5uy_").remove(0), "PLtheirs".into(), "PLmine".into()] {
        let next = trial.post("next", json!({ "playlistId": list })).await;
        assert!(next.to_string().contains("playlistPanelVideoRenderer"), "{list}");
    }
    let radio = trial.post("next", json!({ "videoId": songs[1], "playlistId": format!("RDAMVM{}", songs[1]) })).await;
    assert_eq!(ids(&radio, "videoId", "")[0], songs[1]);
    let mut more = vec![];
    all(&radio, "continuation", &mut more);
    let more = trial.post("next", json!({ "continuation": more[0] })).await;
    assert!(more.to_string().contains("playlistPanelContinuation") && !ids(&more, "videoId", "").is_empty());

    // Covers come through this process
    let mut covers = vec![];
    all(&home, "url", &mut covers);
    let cover = covers.iter().find(|url| url.starts_with("/cover/")).unwrap();
    let (status, bytes) = trial.running.client.file(cover).await.unwrap();
    assert!(status == 200 && bytes.starts_with(b"<svg"));
    assert_eq!(trial.running.client.file(&cover.replacen("/cover/", "/cover/x", 1)).await.unwrap().0, 404);

    let library = trial.browse("FEmusic_liked_albums").await;
    assert!(albums.iter().all(|album| library.contains(album.as_str())), "all albums, starred or not");
    assert!(trial.browse("FEmusic_library_corpus_track_artists").await.contains("The Night Porters"));
}

#[tokio::test(flavor = "multi_thread")]
async fn lyrics_come_with_times_or_without() {
    for open in [true, false] {
        let trial = Trial::new(Traits { open, ..Traits::default() }, false).await;
        let mut seen = false;
        for at in 0..12 {
            let next = trial.post("next", json!({ "videoId": Subsonic::song(at) })).await;
            let Some(page) = ids(&next, "browseId", "MPLYt_").into_iter().next() else { continue };
            let words = trial.browse(&page).await;
            assert_eq!(words.contains("cueRange"), open);
            assert!(words.contains("Source: your music server"));
            seen = true;
            break;
        }
        assert!(seen, "some song has words");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn likes_and_playlists_are_on_the_server() {
    let trial = Trial::new(Traits::default(), false).await;
    let song = Subsonic::song(4);
    trial.post("like/like", json!({ "target": { "videoId": song } })).await;
    assert_eq!(trial.server.deeds().starred, [song]);
    assert!(trial.browse("VLLM").await.contains(song));
    // A dislike takes the star away, and stays here
    trial.post("like/dislike", json!({ "target": { "videoId": song } })).await;
    assert!(trial.server.deeds().starred.is_empty() && trial.server.deeds().ratings.is_empty());

    let home = trial.post("browse", json!({ "browseId": "FEmusic_home" })).await;
    let album = trial.post("browse", json!({ "browseId": ids(&home, "browseId", "MPREb_")[0] })).await;
    trial.post("like/like", json!({ "target": { "playlistId": ids(&album, "playlistId", "OLAK5uy_")[0] } })).await;
    trial.post("subscription/subscribe", json!({ "channelIds": [ids(&album, "browseId", "UC")[0]] })).await;
    let starred = trial.server.deeds().starred.clone();
    assert!(starred.len() == 2 && starred[0].starts_with("al-") && starred[1].starts_with("ar-"));

    let guide = trial.post("guide", json!({})).await.to_string();
    assert!(guide.contains("Morning") && guide.contains("House party"));
    let made = trial.post("playlist/create", json!({ "title": "New & old", "description": "Both", "videoIds": [song] })).await;
    let id = made["playlistId"].as_str().unwrap().to_owned();
    let edit = json!({ "playlistId": id, "actions": [
        { "action": "ACTION_ADD_VIDEO", "addedVideoId": Subsonic::song(5) },
        { "action": "ACTION_REMOVE_VIDEO", "removedVideoId": song },
        { "action": "ACTION_SET_PLAYLIST_NAME", "playlistName": "Only new" },
    ] });
    trial.post("browse/edit_playlist", edit.clone()).await;
    {
        let deeds = trial.server.deeds();
        let list = &deeds.lists["new1"];
        assert_eq!((list.name.as_str(), list.comment.as_str(), &list.songs[..]), ("Only new", "Both", &[Subsonic::song(5).to_owned()][..]));
    }
    assert!(trial.browse(&format!("VL{id}")).await.contains(Subsonic::song(5)));

    // Somebody else's can't be changed, or saved
    let theirs = trial.post("browse", json!({ "browseId": "VLPLtheirs" })).await.to_string();
    assert!(!theirs.contains("BOOKMARK") && !theirs.contains("REMOVE_FROM_PLAYLIST"));
    // Without the server nothing is changed, but what was seen is still there
    trial.server.set_gone(true);
    let refused = trial.running.client.post("browse/edit_playlist", edit).await.unwrap_err().to_string();
    assert!(refused.contains("nothing was changed"), "{refused}");
    let refused = trial.running.client.post("like/like", json!({ "target": { "videoId": song } })).await;
    assert!(refused.is_err());
    assert!(trial.browse("FEmusic_home").await.contains("Recently added"));
    assert!(trial.browse("VLLM").await.contains("No liked songs yet"));
    trial.server.set_gone(false);
    trial.post("playlist/delete", json!({ "playlistId": id })).await;
    assert!(!trial.server.deeds().lists.contains_key("new1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn dislikes_become_one_star_if_wanted() {
    let mut trial = Trial::new(Traits::default(), false).await;
    let bad: Vec<_> = (10..16).map(Subsonic::song).collect();
    for song in &bad {
        trial.post("like/dislike", json!({ "target": { "videoId": song } })).await;
    }
    trial.server.deeds().ratings.extend([(Subsonic::song(20).to_owned(), 1), (Subsonic::song(21).to_owned(), 4)]);
    assert_eq!(trial.running.client.profiles(&ProfileRequest::CountDislikes).await.unwrap(), json!({ "count": 6 }));
    trial.window.send(Command::Prefer(Preference::DislikesAsStar(true)));
    let rated = |window: &Window| window.tasks.iter().any(|task| task.kind == TaskKind::Dislikes && task.done == 6);
    trial.window.until("all ratings", rated).await;
    assert!(bad.iter().all(|song| trial.server.deeds().ratings.get(*song) == Some(&1)));
    // The other way round too
    for _ in 0..200 {
        if trial.running.client.profiles(&ProfileRequest::CountDislikes).await.unwrap()["count"] == 7 {
            break;
        }
        sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(trial.running.client.profiles(&ProfileRequest::CountDislikes).await.unwrap()["count"], 7);

    trial.post("like/removelike", json!({ "target": { "videoId": bad[0] } })).await;
    trial.post("like/like", json!({ "target": { "videoId": bad[1] } })).await;
    trial.post("like/dislike", json!({ "target": { "videoId": Subsonic::song(3) } })).await;
    let ratings = trial.server.deeds().ratings.clone();
    assert!(!ratings.contains_key(bad[0]) && !ratings.contains_key(bad[1]) && ratings[Subsonic::song(3)] == 1);
    trial.window.send(Command::Task(TaskCommand::Clear));
    trial.window.send(Command::Prefer(Preference::DislikesAsStar(false)));
    trial.window.until("the setting", |window| !window.preferences.dislikes_as_star).await;
    trial.post("like/removelike", json!({ "target": { "videoId": bad[2] } })).await;
    assert_eq!(trial.server.deeds().ratings.get(bad[2]), Some(&1), "what was sent stays");
}

#[tokio::test(flavor = "multi_thread")]
async fn songs_come_in_parts_or_whole() {
    for (ranges, at) in [(true, 0), (false, 0), (true, ODD_SONG)] {
        let trial = Trial::new(Traits { ranges, ..Traits::default() }, true).await;
        let song = Subsonic::song(at);
        let player = trial.post("player", json!({ "videoId": song })).await;
        assert_eq!(player["playabilityStatus"]["status"], "OK");
        let format = &player["streamingData"]["adaptiveFormats"][0];
        assert_eq!(format["loudnessDb"], 5.5);
        let (status, bytes) = trial.running.client.file(format["url"].as_str().unwrap()).await.unwrap();
        assert!(status == 200 && bytes.starts_with(b"RIFF"));
        assert_eq!(bytes.len().to_string(), format["contentLength"]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_played_song_stays_on_the_disk() {
    let mut trial = Trial::new(Traits::default(), false).await;
    let song = json!({ "videoId": Subsonic::song(0) });
    let player = trial.post("player", song.clone()).await;
    let url = player["streamingData"]["adaptiveFormats"][0]["url"].as_str().unwrap();
    let (_, bytes) = trial.running.client.file(url).await.unwrap();
    let mut storage = Storage::default();
    for _ in 0..500 {
        storage = trial.running.client.storage().await.unwrap();
        if storage.files > 0 {
            break;
        }
        sleep(Duration::from_millis(20)).await;
    }
    assert_eq!((storage.files, storage.cache_bytes), (1, bytes.len() as u64));
    assert!(storage.page_bytes > 0 && storage.profile_bytes > 0);

    trial.window.send(Command::Quit);
    trial.running.restart().await;
    trial.window = Window::open(&trial.running).await;
    trial.server.set_gone(true);
    assert_eq!(trial.post("player", song.clone()).await, player);
    assert!(trial.running.client.file(url).await.unwrap() == (200, bytes));
    trial.running.client.clear_cache().await.unwrap();
    assert_eq!(trial.running.client.storage().await.unwrap().files, 0);
    assert!(trial.running.client.post("player", song).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn each_kind_of_login_works_and_none_is_written_anywhere() {
    let ldap = Traits { needs_password: true, ..Traits::default() };
    let old = Traits { open: false, ..Traits::default() };
    for (traits, is_key) in [(Traits::default(), false), (Traits::default(), true), (ldap, false), (old, false)] {
        let mut trial = Trial::new(traits, is_key).await;
        assert!(trial.window.profiles.account.as_ref().unwrap().starts_with(USER));
        assert_eq!(trial.window.profiles.profiles[1].kind, ProfileKind::Subsonic);
        assert!(trial.server.deeds().requests.iter().skip(2).all(|request| request.login_in_address != traits.open));
        // It is opened by the key in the keyring
        trial.window.send(Command::Quit);
        trial.running.restart().await;
        assert!(trial.browse("FEmusic_home").await.contains("Recently added"));
        let mut files = vec![trial.running.paths.data.clone(), trial.running.paths.cache.clone(), trial.running.paths.config.clone()];
        while let Some(path) = files.pop() {
            if path.is_dir() {
                files.extend(std::fs::read_dir(path).unwrap().map(|entry| entry.unwrap().path()));
            } else {
                let bytes = std::fs::read(&path).unwrap();
                for secret in [USER, PASSWORD, KEY, "Night Porters", "127.0.0.1"] {
                    let found = bytes.windows(secret.len()).any(|part| part == secret.as_bytes());
                    assert!(!found, "{secret} is in {}", path.display());
                }
            }
        }
    }
    let log = String::from_utf8_lossy(&LOG.lock().unwrap()).into_owned();
    assert!(log.contains("Listening"));
    let hex: String = PASSWORD.bytes().map(|byte| format!("{byte:02x}")).collect();
    for secret in ["sesame", KEY, &hex, "apiKey=", "&t=", "&s=", "?u="] {
        let line = log.lines().find(|line| line.contains(secret));
        assert_eq!(line, None, "{secret} was logged");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_logins_are_explained() {
    LazyLock::force(&LOG);
    let server = Subsonic::start(([127, 0, 0, 1], 0).into(), Traits::default()).await;
    let running = start().await;
    let refused = async |login: NewLogin, pin| running.client.profiles(&connect(login, pin)).await.unwrap_err().to_string();
    let good = login(&server, false);
    assert!(refused(good.clone(), None).await.contains("needs a PIN"));
    assert!(refused(NewLogin { user: "x".into(), ..good.clone() }, Some("2580")).await.contains("user name or password is wrong"));
    assert!(refused(NewLogin { secret: Pin("x".into()), ..login(&server, true) }, Some("2580")).await.contains("API key is wrong"));
    let nowhere = NewLogin { address: "http://127.0.0.1:1".into(), ..good.clone() };
    assert_eq!(refused(nowhere, Some("2580")).await, "No server answers at http://127.0.0.1:1.");
    let secure = NewLogin { address: server.address.replace("http://", ""), ..good.clone() };
    assert!(refused(secure, Some("2580")).await.contains("begin its address with http://"));
    let other = NewLogin { address: running.address.url.clone(), ..good.clone() };
    assert!(refused(other, Some("2580")).await.contains("isn’t an OpenSubsonic server"));

    // Behind a PIN, its library can't be seen
    let mut window = Window::open(&running).await;
    running.client.profiles(&connect(good.clone(), Some("2580"))).await.unwrap();
    window.until("the account", |window| window.profiles.account.is_some()).await;
    running.client.profiles(&ProfileRequest::Lock).await.unwrap();
    window.until("the lock", |window| window.profiles.cover == Some(Cover::Pin) && window.profiles.account.is_none()).await;
    assert_eq!(running.client.file("/cover/x/y?size=300").await.unwrap().0, 423);
    let again = ProfileRequest::SignIn { login: good.clone(), anyway: false };
    assert!(running.client.profiles(&again).await.is_err());
    running.client.profiles(&ProfileRequest::Unlock(Pin("2580".into()))).await.unwrap();
    running.client.profiles(&again).await.unwrap();
    let without = ProfileRequest::SetPin { old: Some(Pin("2580".into())), new: None };
    assert!(running.client.profiles(&without).await.unwrap_err().to_string().contains("needs a PIN"));
    assert!(running.client.profiles(&ProfileRequest::Export).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pin_and_the_keyring_take_turns() {
    let mut trial = Trial::new(Traits::default(), false).await;
    let pin = |old: Option<&str>, new: Option<&str>| {
        let pin = |pin: Option<&str>| pin.map(|pin| Pin(pin.into()));
        ProfileRequest::SetPin { old: pin(old), new: pin(new) }
    };
    trial.running.client.profiles(&pin(None, Some("2580"))).await.unwrap();
    trial.window.send(Command::Quit);
    trial.running.restart().await;
    trial.window = Window::open(&trial.running).await;
    assert_eq!(trial.window.profiles.cover, Some(Cover::Pin));
    trial.running.client.profiles(&ProfileRequest::Unlock(Pin("2580".into()))).await.unwrap();
    trial.running.client.profiles(&pin(Some("2580"), None)).await.unwrap();
    trial.window.send(Command::Quit);
    trial.running.restart().await;
    trial.window = Window::open(&trial.running).await;
    assert!(trial.window.profiles.cover.is_none() && trial.window.profiles.account.is_some());

    // Without its key it can't be opened, and says so
    let id = trial.window.profiles.current.clone();
    if let Some(keyring) = &trial.running.keyring {
        keyring.forget(&id).await;
    }
    trial.window.send(Command::Quit);
    trial.running.restart().await;
    trial.window = Window::open(&trial.running).await;
    assert!(matches!(&trial.window.profiles.cover, Some(Cover::Problem(why)) if why.contains("keyring")));
    trial.running.client.profiles(&ProfileRequest::Open("local".into())).await.unwrap();
    trial.running.client.profiles(&ProfileRequest::Delete(id)).await.unwrap();
}

/// Needs a sound device, which a build server does not have.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a sound device"]
async fn the_server_hears_what_is_playing() {
    let mut trial = Trial::new(Traits::default(), false).await;
    let play = |at: usize| Command::Load(WatchEndpoint { video_id: Some(Subsonic::song(at).into()), ..WatchEndpoint::default() });
    trial.window.send(play(ODD_SONG));
    trial.window.until("sound", |window| window.status.playing && window.status.position > 1.).await;
    trial.until("what is playing", |server| server.deeds().now_playing.as_deref() == Some(Subsonic::song(ODD_SONG))).await;
}
