//! An open profile. Answers requests in the InnerTube format: from the server, from what is remembered of it, or from the
//! listener's library.
use std::{
    collections::HashSet,
    io::{self, Read, Seek, SeekFrom},
    sync::{
        Arc, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

use avocado_innertube::{
    LikeStatus, PageResponse, PlayerResponse,
    server::{Body, File, Reply, Server, Video},
    youtube::LYRICS,
};
use avocado_library::{LIKED_ID, Playlist, PlaylistKind};
use serde::Deserialize;
use serde_json::Value;
use tokio::{
    sync::{Mutex, broadcast},
    task::spawn_blocking,
};

use crate::{
    audio::MediaSource,
    backend::Edit,
    harvest::harvest,
    local::Local,
    overlay,
    server::{Cover, Fault, Subsonic, YouTubeMusic},
    settings::Choices,
    shelf::{Entry, Kept, SongShelf},
    store::{Shelf, Store},
    tasks::{Item, Part},
};

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Everything that a window may ask for.
const ENDPOINTS: &[&str] = &[
    "guide",
    "browse",
    "search",
    "next",
    "player",
    "music/get_search_suggestions",
    "music/get_queue",
    "like/like",
    "like/dislike",
    "like/removelike",
    "subscription/subscribe",
    "subscription/unsubscribe",
    "playlist/get_add_to_playlist",
    "playlist/create",
    "playlist/delete",
    "browse/edit_playlist",
    "share/get_share_panel",
    "feedback",
];

/// A song ready to be decoded, and what the server said about it.
pub struct Audio {
    pub media: Box<dyn MediaSource>,
    /// The same file again, for reading elsewhere in it.
    pub again: Box<dyn MediaSource>,
    pub seconds: Option<f64>,
    pub loudness_db: f64,
    pub video: Option<Video>,
}
pub struct Session {
    /// Of the profile.
    pub id: String,
    server: Arc<dyn Server>,
    /// The same, if it holds the listener's library.
    account: Option<Arc<Subsonic>>,
    /// The same, if the listener is signed in to YouTube Music. Then its pages are theirs already, and nothing is made here.
    google: Option<Arc<YouTubeMusic>>,
    store: Arc<Store>,
    local: Local,
    edits: broadcast::Sender<Edit>,
    offline: AtomicBool,
    /// It was told that the login ended.
    signed_out: AtomicBool,
    /// Requests of the listener that are under way.
    asking: AtomicUsize,
    /// Held while plays are reported, so that none is twice.
    reporting: Mutex<()>,
    /// Whether a play got into the account's history was looked up, which once is enough for.
    checked: AtomicBool,
    /// Playlists of the account that were deleted since the profile was opened.
    deleted: std::sync::Mutex<HashSet<String>>,
    shelf: Option<Arc<SongShelf>>,
}
/// Plays are reported blindly otherwise. Only for the log.
async fn check_history(google: Arc<YouTubeMusic>, video_id: String) {
    // It takes a moment to get there
    tokio::time::sleep(Duration::from_secs(20)).await;
    match google.youtube().remembers(&video_id).await {
        Some(true) => tracing::info!("A play is in the history of the account"),
        Some(false) => tracing::warn!("A play was reported, but isn’t in the history of the account"),
        None => tracing::info!("The history of the account can’t be read"),
    }
}
impl Session {
    /// With the library on this computer.
    pub fn new(id: String, server: Arc<dyn Server>, store: Arc<Store>, edits: broadcast::Sender<Edit>) -> Self {
        Self::open(id, server, None, store, edits)
    }
    /// With the library on that server.
    pub fn with_account(id: String, account: Arc<Subsonic>, store: Arc<Store>, edits: broadcast::Sender<Edit>) -> Self {
        Self::open(id, account.clone(), Some(account), store, edits)
    }
    /// With the library that YouTube Music has.
    pub fn with_google(id: String, google: Arc<YouTubeMusic>, store: Arc<Store>, edits: broadcast::Sender<Edit>) -> Self {
        Self { google: Some(google.clone()), ..Self::open(id, google, None, store, edits) }
    }
    fn open(
        id: String,
        server: Arc<dyn Server>,
        account: Option<Arc<Subsonic>>,
        store: Arc<Store>,
        edits: broadcast::Sender<Edit>,
    ) -> Self {
        let local = Local::new(server.clone(), account.clone(), store.clone());
        let (offline, signed_out, asking, reporting, checked, deleted, shelf) = Default::default();
        Self { id, server, account, google: None, store, local, edits, offline, signed_out, asking, reporting, checked, deleted, shelf }
    }
    /// Songs are kept there.
    pub fn with_shelf(self, shelf: SongShelf) -> Self {
        Self { shelf: Some(Arc::new(shelf)), ..self }
    }
    pub fn account(&self) -> Option<&Arc<Subsonic>> {
        self.account.as_ref()
    }
    pub fn google(&self) -> Option<&YouTubeMusic> {
        self.google.as_deref()
    }
    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }
    fn tell(&self, edit: Edit) {
        // Fails when nobody wants to know
        let _ = self.edits.send(edit);
    }
    /// Where a page can be found by others, from a path such as `/watch?v=…`. On a server of one's own there are none.
    pub fn link(&self, path: &str) -> Option<String> {
        self.account.is_none().then(|| format!("{}{path}", self.server.origin()))
    }
    /// Those of the library, as the side bar lists them.
    pub async fn playlists(&self) -> Vec<Playlist> {
        if self.google.is_none() {
            return self.local.playlists().await;
        }
        listed(&self.post("guide", Body::new()).await.json)
    }

    /// Somebody waits for an answer.
    pub fn is_busy(&self) -> bool {
        self.asking.load(SeqCst) > 0
    }
    /// What the library knows only by id.
    pub fn unknown(&self) -> Vec<Item> {
        self.local.unknown()
    }
    /// Which of these are known after asking the server. Errors are about the server, and fit to be shown.
    pub async fn find_out(&self, items: &[Item]) -> Result<Vec<bool>, String> {
        self.local.find_out(items).await
    }

    /// Copies a part of the library from the server, and says what is to be copied after it. Errors are about the server.
    pub async fn copy(&self, part: &Part) -> Result<Vec<Part>, Fault> {
        let lists = || (self.store.own_playlists(), self.store.saved());
        let before = lists();
        let copied = self.local.copy(part).await?;
        if lists() != before {
            self.tell(Edit::Copied);
        }
        Ok(copied)
    }
    /// A cover by the address that pages have for it.
    pub async fn cover(&self, server: &str, id: &str, size: u32) -> Option<Cover> {
        self.account.as_ref().filter(|account| account.id() == server)?.cover(id, size).await
    }

    fn scrobbles(&self) -> Option<&Subsonic> {
        self.account.as_deref().filter(|_| Choices::load(&self.store).preferences.scrobble)
    }
    /// Lets the server know what can be heard right now.
    pub async fn now_playing(&self, video_id: &str) {
        if let Some(server) = self.scrobbles()
            && let Err(fault) = server.now_playing(video_id).await
        {
            tracing::debug!("What is playing could not be told: {fault}");
        }
    }
    /// A song was heard, long enough to count. `since`: milliseconds since 1970.
    pub fn played(&self, video_id: &str, since: i64) {
        self.store.played(video_id);
        if self.scrobbles().is_some() || self.google.is_some() {
            self.store.owe_play(video_id, since);
        }
    }
    /// Lets the server know which songs were heard, also those from when it was out of reach.
    pub async fn report_plays(&self) {
        let _reporting = self.reporting.lock().await;
        if let Some(google) = &self.google {
            while let Some((number, video_id, _)) = self.store.owed_play() {
                match google.youtube().played(&video_id).await {
                    Ok(sent) => {
                        self.store.settle_play(number);
                        if sent && !self.checked.swap(true, SeqCst) {
                            tokio::spawn(check_history(google.clone(), video_id));
                        }
                    }
                    Err(error) => {
                        self.notice();
                        return tracing::debug!("Plays are reported later: {error}");
                    }
                }
            }
            return;
        }
        while let Some((number, video_id, at)) = self.store.owed_play()
            && let Some(server) = self.scrobbles()
        {
            match server.played(&video_id, at).await {
                // It won't take it later either
                Ok(()) | Err(Fault::Refused(0 | 10 | 70, _)) => self.store.settle_play(number),
                Err(fault) => return tracing::debug!("Plays are reported later: {fault}"),
            }
        }
    }

    pub async fn post(&self, endpoint: &str, body: Body) -> Reply {
        let _asking = Asking::new(&self.asking);
        if !ENDPOINTS.contains(&endpoint) {
            return Reply::failure(404, "There is no such endpoint.", "NOT_FOUND");
        }
        let edit = edit_of(endpoint, &body);
        let deleted = body.get("playlistId").and_then(Value::as_str).filter(|_| endpoint == "playlist/delete").map(str::to_owned);
        let page = body.get("browseId").and_then(Value::as_str).filter(|_| endpoint == "browse").map(str::to_owned);
        let made = match &self.google {
            Some(_) => None,
            // Of what an account has there
            None if endpoint == "feedback" => Some(Reply::not_found()),
            None => self.local.answer(endpoint, &body).await,
        };
        let mut reply = match made {
            Some(reply) => reply,
            None if self.google.is_some() => self.ask(endpoint, body).await,
            None => {
                let mut reply = self.ask(endpoint, body).await;
                if reply.is_ok() {
                    overlay::apply(&mut reply.json, &self.store.marks(), page.as_deref());
                    self.local.complete(page.as_deref(), &mut reply.json).await;
                }
                reply
            }
        };
        if self.account.is_some() && reply.is_ok() {
            overlay::leave_out(&mut reply.json);
        }
        if self.google.is_some() && reply.is_ok() {
            if edit == Some(Edit::Playlists) {
                self.store.expire_pages();
            }
            let mut gone = self.deleted.lock().unwrap_or_else(PoisonError::into_inner);
            gone.extend(deleted.map(|id| id.strip_prefix("VL").unwrap_or(&id).to_owned()));
            if !gone.is_empty() {
                overlay::without_playlists(&mut reply.json, &gone);
            }
        }
        if let Some(edit) = edit.filter(|_| reply.is_ok()) {
            self.tell(edit);
        }
        if let Some(page) = page.filter(|page| page.starts_with(LYRICS))
            && let Some(words) = PageResponse::deserialize(&reply.json).ok().and_then(|response| response.lyrics())
        {
            self.tell(Edit::Lyrics { page, words });
        }
        reply
    }

    /// Ends the login at Google too. Errors are fit to be shown.
    pub async fn sign_out(&self) -> Result<(), String> {
        let google = self.google.as_ref().ok_or("This profile has no account at Google.")?;
        let ended = google.youtube().sign_out().await;
        // The listener knows
        self.signed_out.store(google.youtube().has_ended(), SeqCst);
        ended
    }
    /// Whether the login ended, which any request can find out.
    fn notice(&self) {
        let ended = self.google.as_ref().is_some_and(|google| google.youtube().has_ended());
        if ended && !self.signed_out.swap(true, SeqCst) {
            self.tell(Edit::SignedOut);
        }
    }
    /// Asks the server, unless what it said before is recent enough.
    async fn ask(&self, endpoint: &str, body: Body) -> Reply {
        if endpoint == "player" {
            return self.play(body).await;
        }
        let mut keeping = Keeping::of(endpoint, &body);
        if let Some(keeping) = keeping.as_mut().filter(|keeping| self.account.is_some() && keeping.lasts <= DAY) {
            // It is near, and what is on it can change at any time
            keeping.lasts = Duration::ZERO;
        }
        if let Some(keeping) = keeping.as_mut().filter(|keeping| self.google.is_some() && !keeping.is_general()) {
            // What they liked and saved is all over it
            keeping.lasts = Duration::ZERO;
        }
        let page = body.get("browseId").and_then(Value::as_str).map(str::to_owned);
        let mut old = None;
        if let Some(Keeping { shelf, key, lasts }) = keeping.clone() {
            let store = self.store.clone();
            old = spawn_blocking(move || store.page(shelf, &key)).await.ok().flatten();
            match old {
                Some((json, age)) if age < lasts => return Reply::ok(json),
                _ => {}
            }
        }
        let reply = self.server.post(endpoint, body).await;
        // The library stays readable after a login ended
        let signed_out = reply.status == 401 && self.google.is_some();
        self.notice();
        if (reply.is_unreachable() || signed_out)
            && let Some((json, _)) = old
        {
            if !signed_out && !self.offline.swap(true, SeqCst) {
                self.tell(Edit::Offline);
            }
            return Reply::ok(json);
        }
        if !reply.is_ok() {
            return reply;
        }
        self.offline.store(false, SeqCst);
        let store = self.store.clone();
        let remembered = spawn_blocking(move || {
            store.learn(&harvest(&reply.json, page.as_deref()));
            if let Some(Keeping { shelf, key, .. }) = keeping {
                store.keep_page(shelf, &key, &reply.json);
            }
            reply
        });
        remembered.await.unwrap_or_else(|_| Reply::failure(500, "That page could not be read.", "INTERNAL"))
    }

    /// What there is to say about a song, which is then kept.
    async fn play(&self, body: Body) -> Reply {
        let id = body.get("videoId").and_then(Value::as_str).unwrap_or_default().to_owned();
        if let Some(kept) = self.kept(&id).await {
            return Reply::ok(kept.entry.player_response.clone());
        }
        let reply = self.server.post("player", body).await;
        self.notice();
        if let Some(shelf) = &self.shelf
            && reply.is_ok()
            && reply.json.pointer("/playabilityStatus/status").and_then(Value::as_str) == Some("OK")
            && let Some(file) = self.server.file(&id).await
        {
            let video = self.server.video(&id).await;
            shelf.keep(Arc::downgrade(&self.store), id, file, reply.json.clone(), video);
        }
        reply
    }
    async fn kept(&self, id: &str) -> Option<Arc<Kept>> {
        let (shelf, store, id) = (self.shelf.clone()?, self.store.clone(), id.to_owned());
        // On a server of one's own, another file can take its place
        let lasts = if self.account.is_some() { 7 * DAY } else { 30 * DAY };
        spawn_blocking(move || shelf.get(&store, &id, lasts)).await.ok().flatten().map(Arc::new)
    }
    /// The file behind the address in a `player` response.
    pub async fn file(&self, video_id: &str) -> Option<Arc<dyn File>> {
        match self.kept(video_id).await {
            Some(kept) => Some(kept),
            None => self.server.file(video_id).await,
        }
    }
    pub async fn video(&self, video_id: &str) -> Option<Video> {
        match self.kept(video_id).await {
            Some(kept) => kept.entry.video(),
            None => self.server.video(video_id).await,
        }
    }
    /// The file of the video.
    pub async fn film(&self, video_id: &str) -> Option<Arc<dyn File>> {
        let key = film_key(video_id);
        if let Some(kept) = self.kept(&key).await {
            return Some(kept);
        }
        let film = self.server.film(video_id).await?;
        if let Some(shelf) = &self.shelf {
            shelf.keep(Arc::downgrade(&self.store), key, film.clone(), Value::Null, None);
        }
        Some(film)
    }
    /// The files that belong to a song, if they are kept.
    pub fn kept_of(&self, video_id: &str) -> Vec<Entry> {
        [video_id, &film_key(video_id)].into_iter().filter_map(|key| self.store.kept_song(key, Duration::MAX)).collect()
    }
    /// Has a song at hand that is about to be needed.
    pub async fn prepare(&self, video_id: &str) {
        if self.kept(video_id).await.is_none() {
            self.server.prepare(video_id).await;
        }
    }
    /// Errors are fit to be shown.
    pub async fn audio(&self, video_id: &str) -> Result<Audio, String> {
        let Reply { json, .. } = self.post("player", Body::from_iter([("videoId".into(), video_id.into())])).await;
        if let Some(message) = json.pointer("/error/message").and_then(Value::as_str) {
            return Err(message.into());
        }
        let response = PlayerResponse::deserialize(json).unwrap_or_default();
        let format = response.streaming_data.unwrap_or_default().adaptive_formats.into_iter();
        let format = format.filter(|_| response.playability_status.status == "OK").find(|f| f.url.is_some());
        let unavailable = || response.playability_status.reason.clone().unwrap_or_else(|| "This song is not available.".into());
        let format = format.ok_or_else(unavailable)?;
        let file = self.file(video_id).await.ok_or_else(unavailable)?;
        let video = self.video(video_id).await;
        let media = Box::new(FileReader { file: file.clone(), at: 0 });
        let again = Box::new(FileReader { file, at: 0 });
        let seconds = |field: Option<String>| field?.parse::<f64>().ok().map(|ms| ms / 1000.);
        let loudness_db = format.loudness_db.unwrap_or_default();
        Ok(Audio { media, again, seconds: seconds(format.approx_duration_ms), loudness_db, video })
    }
}

/// What the video of a song is kept as. No song has such an id.
fn film_key(video_id: &str) -> String {
    format!("{video_id} video")
}

/// Counts for as long as it lives, since a request may be given up.
struct Asking<'a>(&'a AtomicUsize);
impl<'a> Asking<'a> {
    fn new(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, SeqCst);
        Self(count)
    }
}
impl Drop for Asking<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, SeqCst);
    }
}

/// How an answer is remembered.
#[derive(Debug, Clone, PartialEq)]
struct Keeping {
    shelf: Shelf,
    key: String,
    /// Until it is asked for again.
    lasts: Duration,
}
impl Keeping {
    /// Looks the same whatever the listener does.
    fn is_general(&self) -> bool {
        self.lasts > DAY || ["FEmusic_home ", "FEmusic_explore "].iter().any(|page| self.key.starts_with(page))
    }
    /// None for what is different every time, or of no use later.
    fn of(endpoint: &str, body: &Body) -> Option<Self> {
        let field = |name: &str| body.get(name).and_then(Value::as_str).unwrap_or_default();
        if endpoint != "browse" {
            return None;
        }
        // Decides what is on the page as well
        let chosen = body.get("formData").map(Value::to_string).unwrap_or_default();
        let (id, params, continuation) = (field("browseId"), field("params"), field("continuation"));
        let (shelf, lasts) = match id {
            // Belongs to a page that is no older
            "" => (Shelf::Personal, HOUR),
            _ if id.starts_with("FE") => (Shelf::Personal, HOUR),
            _ if id.starts_with(LYRICS) => (Shelf::Shared, 30 * DAY),
            // They grow
            _ if id.starts_with("VL") => (Shelf::Shared, 30 * MINUTE),
            _ => (Shelf::Shared, DAY),
        };
        let mut key = [id, params, continuation].join(" ");
        if !chosen.is_empty() {
            key = format!("{key} {chosen}");
        }
        Some(Self { shelf, key, lasts })
    }
}

/// The playlists in a side bar.
fn listed(guide: &Value) -> Vec<Playlist> {
    fn collect(node: &Value, found: &mut Vec<Playlist>) {
        match node {
            Value::Array(items) => items.iter().for_each(|item| collect(item, found)),
            Value::Object(fields) => {
                if let Some(entry) = fields.get("guideEntryRenderer") {
                    let id = entry.pointer("/navigationEndpoint/browseEndpoint/browseId").and_then(Value::as_str);
                    let text = |name: &str| entry.pointer(&format!("/{name}/runs/0/text")).and_then(Value::as_str).unwrap_or_default();
                    if let Some(id) = id.and_then(|id| id.strip_prefix("VL")) {
                        found.push(Playlist {
                            id: id.into(),
                            kind: if id == LIKED_ID { PlaylistKind::Liked } else { PlaylistKind::Own },
                            title: text("formattedTitle").into(),
                            description: String::new(),
                            owner: text("formattedSubtitle").into(),
                            count: None,
                            cover: Value::Null,
                            shared: true,
                        });
                    }
                }
                fields.values().for_each(|value| collect(value, found));
            }
            _ => {}
        }
    }
    let mut found = vec![];
    collect(guide, &mut found);
    found
}

fn edit_of(endpoint: &str, body: &Body) -> Option<Edit> {
    let status = match endpoint {
        "like/like" => LikeStatus::Like,
        "like/dislike" => LikeStatus::Dislike,
        "like/removelike" => LikeStatus::Indifferent,
        "playlist/create" | "playlist/delete" | "browse/edit_playlist" | "feedback" => return Some(Edit::Playlists),
        _ => return None,
    };
    let video_id = body.get("target")?.get("videoId").and_then(Value::as_str);
    // Rating a playlist puts it into the library, or takes it out
    Some(video_id.map_or(Edit::Playlists, |id| Edit::Rated { video_id: id.into(), status }))
}

struct FileReader {
    file: Arc<dyn File>,
    at: u64,
}
impl Read for FileReader {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let bytes = self.file.read(self.at, into.len())?;
        into[..bytes.len()].copy_from_slice(&bytes);
        self.at += bytes.len() as u64;
        Ok(bytes.len())
    }
}
impl Seek for FileReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.file.len().checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}
impl MediaSource for FileReader {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.file.len())
    }
}

#[cfg(test)]
mod tests {
    use avocado_innertube::server::Answer;
    use serde_json::json;

    use super::*;

    /// Counts what it is asked, and says that number.
    #[derive(Default)]
    struct Counter {
        asked: std::sync::atomic::AtomicUsize,
        gone: AtomicBool,
    }
    impl Server for Counter {
        fn id(&self) -> &str {
            "counter"
        }
        fn origin(&self) -> &str {
            "https://avocado.test"
        }
        fn post<'a>(&'a self, _: &'a str, _: Body) -> Answer<'a, Reply> {
            Box::pin(async {
                match self.asked.fetch_add(1, SeqCst) {
                    _ if self.gone.load(SeqCst) => Reply::failure(502, "It can’t be reached.", "UNAVAILABLE"),
                    asked => Reply::ok(json!({ "answer": asked })),
                }
            })
        }
        fn file<'a>(&'a self, _: &'a str) -> Answer<'a, Option<Arc<dyn File>>> {
            Box::pin(async { None })
        }
        fn prepare<'a>(&'a self, _: &'a str) -> Answer<'a, ()> {
            Box::pin(async {})
        }
    }

    #[tokio::test]
    async fn an_old_page_is_asked_for_again_and_used_if_that_fails() {
        let home = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&home.path().join("cache.db"), &home.path().join("local.db"), None).unwrap());
        let server = Arc::new(Counter::default());
        let (tell, mut edits) = broadcast::channel(8);
        let session = Session::new("local".into(), server.clone(), store.clone(), tell);
        let page = async |id: &str| {
            let body = json!({ "browseId": id });
            session.post("browse", body.as_object().unwrap().clone()).await
        };
        assert_eq!(page("MPREb_1").await.json["answer"], 0);
        assert_eq!(page("MPREb_1").await.json["answer"], 0, "it is recent");
        assert_eq!(page("MPREb_2").await.json["answer"], 1);

        store.age_pages(2 * DAY);
        assert_eq!(page("MPREb_1").await.json["answer"], 2);
        store.age_pages(2 * DAY);
        server.gone.store(true, SeqCst);
        assert_eq!(page("MPREb_1").await.json["answer"], 2);
        assert_eq!(page("MPREb_2").await.json["answer"], 1);
        assert_eq!(edits.try_recv(), Ok(Edit::Offline));
        assert!(edits.try_recv().is_err(), "said once");
        assert!(page("MPREb_3").await.is_unreachable());
    }

    #[tokio::test]
    async fn plays_from_when_the_server_was_away_are_reported_later() {
        use avocado_testkit::subsonic::{self, PASSWORD, Traits, USER};

        use crate::{
            protocol::{NewLogin, Pin},
            server::{Client, Tried},
        };
        let server = subsonic::Subsonic::start(([127, 0, 0, 1], 0).into(), Traits::default()).await;
        let login = NewLogin { address: server.address.clone(), user: USER.into(), secret: Pin(PASSWORD.into()), is_key: false };
        let Ok(Tried::Works(login)) = Client::sign_in(&login, false).await else { panic!("the login is right") };
        let home = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&home.path().join("cache.db"), &home.path().join("me.db"), None).unwrap());
        let account = Arc::new(Subsonic::new("me".into(), login, home.path().join("songs")));
        let session = Session::with_account("me".into(), account, store.clone(), broadcast::channel(8).0);
        server.set_gone(true);
        let song = subsonic::Subsonic::song;
        session.played(song(0), 1000);
        session.played("deleted-meanwhile", 1500);
        session.played(song(1), 2000);
        session.report_plays().await;
        assert!(server.deeds().plays.is_empty());
        server.set_gone(false);
        tokio::join!(session.report_plays(), session.report_plays());
        assert_eq!(server.deeds().plays, [(song(0).into(), 1000), (song(1).into(), 2000)]);
        // Not if that is turned off
        let mut choices = Choices::load(&store);
        choices.preferences.scrobble = false;
        choices.save(&store);
        session.played(song(2), 3000);
        session.report_plays().await;
        assert_eq!((server.deeds().plays.len(), store.owed_play()), (2, None));
        assert_eq!(store.plays(1), [song(2)]);
    }

    #[test]
    fn the_charts_of_two_countries_are_kept_apart() {
        let key = |body: Value| Keeping::of("browse", body.as_object().unwrap()).unwrap().key;
        let country = |code: &str| key(json!({ "browseId": "FEmusic_charts", "formData": { "selectedValues": [code] } }));
        assert_ne!(country("JP"), country("AR"));
        // As pages were kept before there were any
        assert_eq!(key(json!({ "browseId": "FEmusic_charts" })), "FEmusic_charts  ");
    }
}
