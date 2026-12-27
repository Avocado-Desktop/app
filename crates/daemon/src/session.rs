//! An open profile. Answers requests in the InnerTube format: from the server, from what is remembered of it, or from the
//! listener's library.
use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

use avocado_innertube::{
    LikeStatus, PageResponse, PlayerResponse,
    server::{Body, File, Reply, Server},
    youtube::LYRICS,
};
use avocado_library::Playlist;
use serde::Deserialize;
use serde_json::Value;
use tokio::{sync::broadcast, task::spawn_blocking};

use crate::{
    audio::MediaSource,
    backend::Edit,
    harvest::harvest,
    local::Local,
    overlay,
    store::{Shelf, Store},
    tasks::Item,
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
];

/// A song ready to be decoded, and what the server said about it.
pub struct Audio {
    pub media: Box<dyn MediaSource>,
    /// The same file again, for reading elsewhere in it.
    pub again: Box<dyn MediaSource>,
    pub seconds: Option<f64>,
    pub loudness_db: f64,
}
pub struct Session {
    /// Of the profile.
    pub id: String,
    server: Arc<dyn Server>,
    store: Arc<Store>,
    local: Local,
    edits: broadcast::Sender<Edit>,
    offline: AtomicBool,
    /// Requests of the listener that are under way.
    asking: AtomicUsize,
}
impl Session {
    pub fn new(id: String, server: Arc<dyn Server>, store: Arc<Store>, edits: broadcast::Sender<Edit>) -> Self {
        let local = Local::new(server.clone(), store.clone());
        Self { id, server, store, local, edits, offline: AtomicBool::default(), asking: AtomicUsize::default() }
    }
    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }
    fn tell(&self, edit: Edit) {
        // Fails when nobody wants to know
        let _ = self.edits.send(edit);
    }
    /// Where a page can be found by others, from a path such as `/watch?v=…`.
    pub fn link(&self, path: &str) -> String {
        format!("{}{path}", self.server.origin())
    }
    /// Those of the library, as the side bar lists them.
    pub async fn playlists(&self) -> Vec<Playlist> {
        self.local.playlists().await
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

    pub async fn post(&self, endpoint: &str, body: Body) -> Reply {
        let _asking = Asking::new(&self.asking);
        if !ENDPOINTS.contains(&endpoint) {
            return Reply::failure(404, "There is no such endpoint.", "NOT_FOUND");
        }
        let edit = edit_of(endpoint, &body);
        let page = body.get("browseId").and_then(Value::as_str).filter(|_| endpoint == "browse").map(str::to_owned);
        let reply = match self.local.answer(endpoint, &body).await {
            Some(reply) => reply,
            None => {
                let mut reply = self.ask(endpoint, body).await;
                if reply.is_ok() {
                    overlay::apply(&mut reply.json, &self.store.marks(), page.as_deref());
                    self.local.complete(page.as_deref(), &mut reply.json).await;
                }
                reply
            }
        };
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

    /// Asks the server, unless what it said before is recent enough.
    async fn ask(&self, endpoint: &str, body: Body) -> Reply {
        let keeping = Keeping::of(endpoint, &body);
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
        if reply.is_unreachable()
            && let Some((json, _)) = old
        {
            if !self.offline.swap(true, SeqCst) {
                self.tell(Edit::Offline);
            }
            return Reply::ok(json);
        }
        if !reply.is_ok() || endpoint == "player" {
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

    /// The file behind the address in a `player` response.
    pub async fn file(&self, video_id: &str) -> Option<Arc<dyn File>> {
        self.server.file(video_id).await
    }
    /// Has a song at hand that is about to be needed.
    pub async fn prepare(&self, video_id: &str) {
        self.server.prepare(video_id).await;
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
        let media = Box::new(FileReader { file: file.clone(), at: 0 });
        let again = Box::new(FileReader { file, at: 0 });
        let seconds = |field: Option<String>| field?.parse::<f64>().ok().map(|ms| ms / 1000.);
        Ok(Audio { media, again, seconds: seconds(format.approx_duration_ms), loudness_db: format.loudness_db.unwrap_or_default() })
    }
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
    /// None for what is different every time, or of no use later.
    fn of(endpoint: &str, body: &Body) -> Option<Self> {
        let field = |name: &str| body.get(name).and_then(Value::as_str).unwrap_or_default();
        if endpoint != "browse" {
            return None;
        }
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
        Some(Self { shelf, key: [id, params, continuation].join(" "), lasts })
    }
}

fn edit_of(endpoint: &str, body: &Body) -> Option<Edit> {
    let status = match endpoint {
        "like/like" => LikeStatus::Like,
        "like/dislike" => LikeStatus::Dislike,
        "like/removelike" => LikeStatus::Indifferent,
        "playlist/create" | "playlist/delete" | "browse/edit_playlist" => return Some(Edit::Playlists),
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
}
