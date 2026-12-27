//! What all profiles share, and the one that is open.
use std::sync::{Arc, PoisonError, RwLock};

use avocado_innertube::{
    LikeStatus,
    server::{Body, Reply},
};
use tokio::sync::broadcast;

use crate::{components::Components, package::Package, session::Session, shelf::CacheFiles, tasks::Tasks};

/// Something passed through here that others may show too.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    Rated {
        video_id: String,
        status: LikeStatus,
    },
    Playlists,
    /// The server had other playlists than this computer.
    Copied,
    /// A page of lyrics was read.
    Lyrics {
        page: String,
        words: String,
    },
    /// The server can't be reached, so a page came from the past.
    Offline,
    /// Google ended the listener's login.
    SignedOut,
    /// Another profile was opened, or this one was locked or unlocked.
    Profile,
}

/// Which profile is open, and for whom.
#[derive(Clone, Default)]
struct Open {
    session: Option<Arc<Session>>,
    /// Music goes on, but nothing of the library is told.
    locked: bool,
}

pub struct Backend {
    components: Components,
    files: Arc<CacheFiles>,
    package: Package,
    tasks: Tasks,
    open: RwLock<Open>,
    edits: broadcast::Sender<Edit>,
}
impl Backend {
    pub fn new(components: Components, files: Arc<CacheFiles>, package: Package) -> Self {
        let tasks = Tasks::new(components.clone());
        Self { components, files, package, tasks, open: RwLock::default(), edits: broadcast::channel(64).0 }
    }
    pub fn components(&self) -> &Components {
        &self.components
    }
    pub fn files(&self) -> &Arc<CacheFiles> {
        &self.files
    }
    pub fn package(&self) -> &Package {
        &self.package
    }
    pub fn tasks(&self) -> &Tasks {
        &self.tasks
    }
    pub fn edits(&self) -> broadcast::Receiver<Edit> {
        self.edits.subscribe()
    }
    /// For sessions, to tell about theirs.
    pub fn editor(&self) -> broadcast::Sender<Edit> {
        self.edits.clone()
    }
    fn open(&self) -> Open {
        self.open.read().unwrap_or_else(PoisonError::into_inner).clone()
    }
    fn change(&self, change: impl FnOnce(&mut Open)) {
        change(&mut self.open.write().unwrap_or_else(PoisonError::into_inner));
        // Fails when nobody wants to know
        let _ = self.edits.send(Edit::Profile);
    }
    /// Even if it is locked: this is for the music.
    pub fn session(&self) -> Option<Arc<Session>> {
        self.open().session
    }
    /// For everything that shows or changes the library.
    pub fn unlocked(&self) -> Option<Arc<Session>> {
        let open = self.open();
        open.session.filter(|_| !open.locked)
    }
    pub fn set_session(&self, session: Option<Arc<Session>>) {
        self.tasks.follow(session.clone());
        self.change(|open| *open = Open { session, locked: false });
    }
    pub fn set_locked(&self, locked: bool) {
        self.change(|open| open.locked = locked);
    }

    pub async fn post(&self, endpoint: &str, body: Body) -> Reply {
        match self.unlocked() {
            Some(session) => session.post(endpoint, body).await,
            None => Reply::failure(423, "This profile is locked.", "LOCKED"),
        }
    }
}
