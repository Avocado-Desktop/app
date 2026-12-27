//! Work in the background that takes longer. Tasks of a profile are written down in it and done step by step while it is open, so
//! they survive an end at any point: at most the last few steps are done once more. The rest is told by those who do it.
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tokio::{
    sync::{Notify, watch},
    task::JoinHandle,
    time::{sleep, timeout},
};

use crate::{
    components::Components,
    protocol::{ComponentState, ComponentsCommand, ComponentsState, Problem, Task, TaskCommand, TaskId, TaskState},
    session::Session,
    store::{Saved, Stage, Step, Store},
};

/// Between two requests, so that the server isn't flooded.
const GAP: Duration = Duration::from_secs(1);
/// How often it is looked whether the listener's own requests are through.
const POLITE: Duration = Duration::from_millis(100);
/// Before the server is tried again, longer each time.
const SOON: Duration = Duration::from_secs(15);
const LATE: Duration = Duration::from_secs(10 * 60);

/// What a task does with its steps. The names are written down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Finds out what songs, albums, playlists and artists are that a library knows only by their ids.
    Details,
}
impl Kind {
    const ALL: [Self; 1] = [Self::Details];

    fn name(self) -> &'static str {
        match self {
            Self::Details => "details",
        }
    }
    fn of(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }
    fn title(self) -> &'static str {
        match self {
            Self::Details => "Getting song details",
        }
    }
    /// How many steps are taken at once.
    fn batch(self) -> usize {
        match self {
            Self::Details => 50,
        }
    }
    /// What went wrong with each step. An error is about the server: the steps are tried again later.
    async fn take(self, session: &Session, steps: &[Step]) -> Result<Vec<Option<String>>, String> {
        match self {
            Self::Details => {
                let read = |step: &Step| serde_json::from_str::<Item>(&step.item).ok();
                let items: Vec<_> = steps.iter().map(read).collect();
                let known = session.find_out(&items.iter().flatten().cloned().collect::<Vec<_>>()).await?;
                let mut known = known.into_iter();
                let answer = |item: Option<Item>| match item {
                    Some(_) if known.next() == Some(true) => None,
                    _ => Some("YouTube Music doesn’t know it any more.".to_owned()),
                };
                Ok(items.into_iter().map(answer).collect())
            }
        }
    }
}

/// By its id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Item {
    Song(String),
    /// An album or a playlist.
    List(String),
    Artist(String),
}
fn describe(item: &str) -> String {
    match serde_json::from_str(item) {
        Ok(Item::Song(id)) => format!("Song {id}"),
        Ok(Item::List(id)) => format!("Album or playlist {id}"),
        Ok(Item::Artist(id)) => format!("Artist {id}"),
        Err(_) => item.to_owned(),
    }
}

/// Clones are the same.
#[derive(Clone)]
pub struct Tasks(Arc<Inner>);
struct Inner {
    components: Components,
    open: Mutex<Open>,
    /// A task was added or changed.
    wake: Notify,
    state: watch::Sender<Arc<Vec<Task>>>,
}
#[derive(Default)]
struct Open {
    session: Option<Arc<Session>>,
    /// Counts them.
    number: u64,
    worker: Option<JoinHandle<()>>,
    /// The one that is being worked on.
    running: Option<i64>,
    /// Why nothing goes on right now.
    held: Option<String>,
}

impl Tasks {
    pub fn new(components: Components) -> Self {
        Self(Arc::new(Inner { components, open: Mutex::default(), wake: Notify::new(), state: watch::Sender::default() }))
    }
    /// Has what the components do in the list too.
    pub fn start(&self) {
        let (this, mut components) = (self.clone(), self.0.components.state());
        self.publish();
        tokio::spawn(async move {
            while components.changed().await.is_ok() {
                components.borrow_and_update();
                this.publish();
            }
        });
    }
    pub fn state(&self) -> watch::Receiver<Arc<Vec<Task>>> {
        self.0.state.subscribe()
    }
    fn open(&self) -> MutexGuard<'_, Open> {
        self.0.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Goes on with the tasks of another profile. Those of the one before wait until it is back.
    pub fn follow(&self, session: Option<Arc<Session>>) {
        {
            let mut open = self.open();
            if let Some(worker) = open.worker.take() {
                worker.abort();
            }
            // One that was ended may still have a word to say
            let number = open.number + 1;
            let worker = session.clone().map(|session| tokio::spawn(self.clone().work(session, number)));
            *open = Open { session, number, worker, ..Open::default() };
        }
        self.publish();
    }

    /// Looks for what the library knows only by id, and finds out more if there is anything.
    pub fn find_details(&self) {
        let Some(session) = self.open().session.clone() else { return };
        let items: Vec<_> = session.unknown().iter().filter_map(|item| serde_json::to_string(item).ok()).collect();
        if session.store().add_task(Kind::Details.name(), &items) {
            self.changed();
        }
    }
    pub fn obey(&self, command: TaskCommand) {
        let store = self.open().session.as_ref().map(|session| session.store().clone());
        let own = |act: &dyn Fn(&Store) -> bool| {
            if let Some(store) = &store {
                // False only if it has changed meanwhile
                let _ = act(store);
            }
        };
        match command {
            TaskCommand::Pause(TaskId::Own(id)) => own(&|store| store.set_task(id, Stage::Paused)),
            TaskCommand::Resume(TaskId::Own(id)) => own(&|store| store.set_task(id, Stage::Going)),
            TaskCommand::Stop(TaskId::Own(id)) => own(&|store| store.set_task(id, Stage::Stopped)),
            TaskCommand::Retry(TaskId::Own(id)) => own(&|store| store.retry_task(id)),
            TaskCommand::Retry(TaskId::Components) => self.0.components.obey(ComponentsCommand::Check),
            TaskCommand::Pause(TaskId::Components) | TaskCommand::Resume(TaskId::Components) | TaskCommand::Stop(TaskId::Components) => {}
            TaskCommand::Clear => own(&|store| store.clear_tasks()),
        }
        self.changed();
    }
    fn changed(&self) {
        self.0.wake.notify_one();
        self.publish();
    }

    /// One task after the other, for as long as the profile is open.
    async fn work(self, session: Arc<Session>, number: u64) {
        let mut wait = SOON;
        loop {
            let store = session.store();
            let next = store.tasks().into_iter().filter(|task| task.stage == Stage::Going);
            let next = next.filter_map(|task| Some((task.id, Kind::of(&task.kind)?))).next();
            let Some((id, kind)) = next else {
                self.tell(number, None, None);
                self.0.wake.notified().await;
                continue;
            };
            self.tell(number, Some(id), None);
            // What the listener does goes first
            while session.is_busy() {
                sleep(POLITE).await;
            }
            let steps = store.next_steps(id, kind.batch());
            match kind.take(&session, &steps).await {
                Ok(problems) => {
                    let finished: Vec<_> = steps.iter().map(|step| step.position).zip(problems).collect();
                    store.finish_steps(id, &finished);
                    wait = SOON;
                    self.publish();
                    sleep(GAP).await;
                }
                Err(reason) => {
                    self.tell(number, Some(id), Some(reason));
                    // Or until the listener does something about it
                    let _ = timeout(wait, self.0.wake.notified()).await;
                    wait = (wait * 2).min(LATE);
                }
            }
        }
    }
    fn tell(&self, number: u64, running: Option<i64>, held: Option<String>) {
        {
            let mut open = self.open();
            if open.number == number {
                (open.running, open.held) = (running, held);
            }
        }
        self.publish();
    }

    fn publish(&self) {
        // Held while the list is made, so that an older one can't come after a newer one
        let open = self.open();
        let mut tasks: Vec<_> = of_components(&self.0.components.state().borrow()).into_iter().collect();
        if let Some(session) = &open.session {
            tasks.extend(session.store().tasks().into_iter().rev().filter_map(|task| of_profile(task, &open)));
        }
        self.0.state.send_if_modified(|last| {
            let differs = **last != tasks;
            *last = Arc::new(tasks);
            differs
        });
    }
}

fn of_profile(task: Saved, open: &Open) -> Option<Task> {
    let state = match task.stage {
        Stage::Going if open.running != Some(task.id) => TaskState::Waiting,
        Stage::Going => open.held.clone().map_or(TaskState::Running, TaskState::Held),
        Stage::Paused => TaskState::Paused,
        Stage::Stopped => TaskState::Stopped,
        Stage::Done => TaskState::Done,
    };
    let kind = Kind::of(&task.kind)?;
    Some(Task {
        id: TaskId::Own(task.id),
        title: kind.title().into(),
        state,
        done: task.done,
        failed: task.failed,
        total: Some(task.total),
        problems: task.problems.into_iter().map(|(item, why)| Problem { what: describe(&item), why }).collect(),
        // One that is over in a moment needs no buttons
        controls: task.total > kind.batch(),
        routine: false,
    })
}
/// While there is something to tell. In percent, if anything is downloaded.
fn of_components(state: &ComponentsState) -> Option<Task> {
    let busy = |state: &ComponentState| matches!(state, ComponentState::Downloading(_) | ComponentState::Preparing);
    let problems: Vec<_> = state
        .components
        .iter()
        .filter_map(|component| match &component.state {
            ComponentState::Failed(why) => Some(Problem { what: component.name.clone(), why: why.clone() }),
            _ => None,
        })
        .chain(state.problem.clone().map(|why| Problem { what: "List of components".into(), why }))
        .collect();
    let working: Vec<_> = state.components.iter().filter(|component| busy(&component.state)).collect();
    if !state.used || (!state.checking && working.is_empty() && problems.is_empty()) {
        return None;
    }
    let percent =
        working.iter().map(|component| if let ComponentState::Downloading(percent) = component.state { percent.into() } else { 100 });
    let percent = percent.sum::<usize>().checked_div(working.len());
    // Without any, no song plays
    let any = state.components.iter().any(|component| component.version.is_some());
    let running = state.checking || !working.is_empty();
    Some(Task {
        id: TaskId::Components,
        title: if working.is_empty() && running { "Looking for updates of components" } else { "Installing components" }.into(),
        state: if running { TaskState::Running } else { TaskState::Done },
        done: percent.unwrap_or_default(),
        failed: problems.len(),
        total: percent.map(|_| 100),
        problems,
        controls: false,
        routine: any && working.is_empty(),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};

    use avocado_innertube::server::{Answer, Body, File, Reply, Server};
    use serde_json::{Value, json};
    use tempfile::TempDir;
    use tokio::{sync::broadcast, time::Instant};

    use super::*;
    use crate::store::Export;

    /// Knows every song but those that begin with "x".
    #[derive(Default)]
    struct Shop {
        asked: AtomicUsize,
        gone: AtomicBool,
    }
    impl Server for Shop {
        fn id(&self) -> &str {
            "shop"
        }
        fn origin(&self) -> &str {
            "https://avocado.test"
        }
        fn post<'a>(&'a self, _: &'a str, body: Body) -> Answer<'a, Reply> {
            Box::pin(async move {
                self.asked.fetch_add(1, SeqCst);
                // Takes its time
                sleep(Duration::from_millis(50)).await;
                if self.gone.load(SeqCst) {
                    return Reply::failure(502, "YouTube Music could not be reached.", "UNAVAILABLE");
                }
                let ids = body.get("videoIds").and_then(Value::as_array).cloned().unwrap_or_default();
                // As YouTube does it
                if ids.iter().filter_map(Value::as_str).any(|id| id.starts_with('x')) {
                    return Reply::failure(500, "Internal error encountered.", "INTERNAL");
                }
                let known = ids.iter().filter_map(Value::as_str);
                let song = |id: &str| {
                    json!({ "content": { "playlistPanelVideoRenderer": {
                        "videoId": id, "title": { "runs": [{ "text": id }] }, "lengthText": { "runs": [{ "text": "3:00" }] },
                        "shortBylineText": { "runs": [{ "text": "Somebody" }] },
                        "thumbnail": { "thumbnails": [{ "url": "https://avocado.test/a", "width": 60, "height": 60 }] },
                    } } })
                };
                Reply::ok(json!({ "queueDatas": known.map(song).collect::<Vec<_>>() }))
            })
        }
        fn file<'a>(&'a self, _: &'a str) -> Answer<'a, Option<Arc<dyn File>>> {
            Box::pin(async { None })
        }
    }

    struct Trial {
        home: TempDir,
        shop: Arc<Shop>,
        tasks: Tasks,
    }
    impl Trial {
        fn new() -> Self {
            let home = tempfile::tempdir().unwrap();
            let tasks = Tasks::new(Components::open(home.path().join("components"), None));
            Self { home, shop: Arc::default(), tasks }
        }
        /// As after a start.
        fn open(&self) -> Arc<Store> {
            let store = Store::open(&self.home.path().join("cache.db"), &self.home.path().join("local.db"), None).unwrap();
            let store = Arc::new(store);
            let session = Session::new("local".into(), self.shop.clone(), store.clone(), broadcast::channel(8).0);
            self.tasks.follow(Some(Arc::new(session)));
            store
        }
        async fn until(&self, what: &str, done: impl Fn(&Task) -> bool) -> Task {
            let mut state = self.tasks.state();
            let found = timeout(Duration::from_secs(3600), state.wait_for(|tasks| tasks.first().is_some_and(&done))).await;
            found.unwrap_or_else(|_| panic!("waited in vain for {what}")).unwrap()[0].clone()
        }
    }
    fn library(songs: usize) -> Export {
        let ids = (0..songs).map(|n| if n % 40 == 7 { format!("x{n}") } else { format!("s{n}") });
        serde_json::from_value(json!({ "likes": ids.map(|id| json!({ "id": id })).collect::<Vec<_>>() })).unwrap()
    }
    fn own(task: &Task) -> TaskId {
        task.id
    }

    #[tokio::test(start_paused = true)]
    async fn an_end_at_any_point_changes_nothing_about_the_result() {
        let (whole, asked) = {
            let trial = Trial::new();
            trial.open().import(&library(230)).unwrap();
            trial.tasks.find_details();
            let whole = trial.until("the end", |task| task.state == TaskState::Done).await;
            (whole, trial.shop.asked.load(SeqCst))
        };
        assert_eq!((whole.done, whole.failed, whole.total, whole.controls), (224, 6, Some(230), true));
        assert_eq!(whole.problems[0].what, "Song x207", "newest likes come first");

        let trial = Trial::new();
        trial.open().import(&library(230)).unwrap();
        trial.tasks.find_details();
        // Every 30 ms falls into requests, between them, and into the wait after them
        let mut ends = 0;
        let mut lasts = Duration::from_millis(30);
        while trial.tasks.state().borrow()[0].state != TaskState::Done {
            let _ = timeout(lasts, trial.until("the end", |task| task.state == TaskState::Done)).await;
            trial.tasks.follow(None);
            assert!(trial.tasks.state().borrow().is_empty());
            trial.open();
            ends += 1;
            lasts = Duration::from_millis(30 + (ends * 37) % 1100);
        }
        assert!(ends > 5);
        assert_eq!(trial.until("the end", |_| true).await, whole);
        // What was found out before an end isn't asked for again, only the search for what is gone
        assert!(trial.shop.asked.load(SeqCst) <= asked + 12 * usize::try_from(ends).unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn it_can_be_paused_stopped_and_tried_again() {
        let trial = Trial::new();
        trial.open().import(&library(120)).unwrap();
        trial.tasks.find_details();
        let task = trial.until("a beginning", |task| task.done > 0).await;
        trial.tasks.obey(TaskCommand::Pause(own(&task)));
        sleep(Duration::from_secs(60)).await;
        let task = trial.until("the pause", |task| task.state == TaskState::Paused).await;
        let before = task.done + task.failed;
        assert!(before < 120);
        // Also over a start
        let store = trial.open();
        sleep(Duration::from_secs(60)).await;
        assert_eq!(trial.until("the pause", |_| true).await, task);

        trial.tasks.obey(TaskCommand::Stop(own(&task)));
        trial.tasks.obey(TaskCommand::Resume(own(&task)));
        assert_eq!(trial.until("the stop", |_| true).await.state, TaskState::Stopped);
        trial.tasks.obey(TaskCommand::Retry(own(&task)));
        let task = trial.until("the end", |task| task.state == TaskState::Done).await;
        assert_eq!((task.done, task.failed), (117, 3));
        assert_eq!(store.song("s1", false).unwrap().title, "s1");
        trial.tasks.obey(TaskCommand::Clear);
        assert!(trial.tasks.state().borrow().is_empty());
        trial.tasks.find_details();
        assert_eq!(trial.until("what is still unknown", |_| true).await.total, Some(3));
    }

    #[tokio::test(start_paused = true)]
    async fn without_a_server_it_waits_longer_each_time() {
        let trial = Trial::new();
        trial.shop.gone.store(true, SeqCst);
        trial.open().import(&library(10)).unwrap();
        trial.tasks.find_details();
        let held = |task: &Task| task.state == TaskState::Held("YouTube Music could not be reached.".into());
        trial.until("the reason", held).await;
        sleep(Duration::from_secs(60 * 60)).await;
        let asked = trial.shop.asked.load(SeqCst);
        assert!((6..15).contains(&asked), "{asked}");
        trial.shop.gone.store(false, SeqCst);
        let since = Instant::now();
        let task = trial.until("the end", |task| task.state == TaskState::Done).await;
        assert!(since.elapsed() <= LATE + GAP && task.failed == 1);
    }
}
