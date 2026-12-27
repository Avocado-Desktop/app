//! Work in the background that takes longer. Tasks of a profile are written down in it and done step by step while it is open, so
//! they survive an end at any point: at most the last few steps are done once more. The rest is told by those who do it.
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use avocado_library::LikeStatus;
use serde::{Deserialize, Serialize};
use tokio::{
    sync::{Notify, watch},
    task::JoinHandle,
    time::{sleep, timeout},
};

use crate::{
    components::Components,
    protocol::{ComponentState, ComponentsCommand, ComponentsState, Problem, Task, TaskCommand, TaskId, TaskKind, TaskState},
    server::Fault,
    session::Session,
    store::{Saved, Stage, Step, Store},
};

/// How often it is looked whether the listener's own requests are through.
const POLITE: Duration = Duration::from_millis(100);
/// Before the server is tried again, longer each time.
const SOON: Duration = Duration::from_secs(15);
const LATE: Duration = Duration::from_secs(10 * 60);
/// How often it is looked what has changed on a server.
const REFRESH: Duration = Duration::from_secs(60 * 60);
/// In the profile, that its library was copied from its server before.
const COPIED: &str = "copied";

/// What is done with the steps of a task. The names are written down.
impl TaskKind {
    const OWN: [Self; 4] = [Self::Details, Self::Library, Self::Refresh, Self::Dislikes];

    fn name(self) -> &'static str {
        match self {
            Self::Components => "components",
            Self::Details => "details",
            Self::Library => "library",
            Self::Refresh => "refresh",
            Self::Dislikes => "dislikes",
        }
    }
    fn of(name: &str) -> Option<Self> {
        Self::OWN.into_iter().find(|kind| kind.name() == name)
    }
    fn title(self) -> &'static str {
        match self {
            Self::Components => "Installing components",
            Self::Details => "Getting song details",
            Self::Library => "Loading your library",
            Self::Refresh => "Refreshing your library",
            Self::Dislikes => "Rating disliked songs 1 star",
        }
    }
    /// How many steps are taken at once.
    fn batch(self) -> usize {
        if self == Self::Details { 50 } else { 1 }
    }
    /// Between two requests, so that the server isn't flooded.
    fn gap(self) -> Duration {
        match self {
            Self::Components | Self::Details => Duration::from_secs(1),
            Self::Library | Self::Refresh => Duration::from_millis(200),
            Self::Dislikes => Duration::from_millis(500),
        }
    }
    /// An error is about the server: the steps are tried again later.
    async fn take(self, session: &Session, steps: &[Step]) -> Result<Taken, String> {
        const GONE: &str = "It can’t be found any more.";
        let read = |step: &Step| serde_json::from_str::<Item>(&step.item).ok();
        let mut taken = Taken::default();
        match self {
            Self::Components => {}
            Self::Details => {
                let items: Vec<_> = steps.iter().map(read).collect();
                let known = session.find_out(&items.iter().flatten().cloned().collect::<Vec<_>>()).await?;
                let mut known = known.into_iter();
                let answer = |item: Option<Item>| match item {
                    Some(_) if known.next() == Some(true) => None,
                    _ => Some(GONE.to_owned()),
                };
                taken.problems = items.into_iter().map(answer).collect();
            }
            Self::Library | Self::Refresh => {
                for step in steps {
                    let Ok(part) = serde_json::from_str::<Part>(&step.item) else {
                        taken.problems.push(Some(GONE.into()));
                        continue;
                    };
                    let more = refusal(session.copy(&part).await)?;
                    taken.problems.push(more.as_ref().err().cloned());
                    taken.more.extend(more.unwrap_or_default());
                }
            }
            Self::Dislikes => {
                for step in steps {
                    let song = match read(step) {
                        Some(Item::Song(id)) => id,
                        _ => String::new(),
                    };
                    // The listener may have thought better of it
                    let still = session.store().marks().like_status(&song) == LikeStatus::Dislike;
                    let rated = match session.account().filter(|_| still) {
                        Some(account) => refusal(account.set_rating(&song, 1).await)?,
                        None => Ok(()),
                    };
                    taken.problems.push(rated.err());
                }
            }
        }
        Ok(taken)
    }
}
#[derive(Default)]
struct Taken {
    /// What went wrong with each step.
    problems: Vec<Option<String>>,
    /// Steps that they led to.
    more: Vec<Part>,
}
/// Tells what is wrong with one thing (inside) from what is wrong with the server.
fn refusal<T>(done: Result<T, Fault>) -> Result<Result<T, String>, String> {
    match done {
        Ok(done) => Ok(Ok(done)),
        Err(fault) if fault.is_about_one() => Ok(Err(fault.to_string())),
        Err(fault) => Err(fault.to_string()),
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
/// Of a library on a server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Artists,
    /// All of them, from a position on.
    Albums(usize),
    /// Everything that has a star.
    Starred,
    /// Without their songs.
    Playlists,
    /// The songs of one of them.
    List(String),
    /// All of them, from a position on, to see which have 1 star. Only if that means something.
    Songs(usize),
}
fn describe(item: &str, store: &Store) -> String {
    if let Ok(part) = serde_json::from_str(item) {
        return match part {
            Part::Artists => "Artists".into(),
            Part::Albums(_) => "Albums".into(),
            Part::Starred => "Starred songs, albums and artists".into(),
            Part::Playlists => "Playlists".into(),
            // The same as an item
            Part::List(id) => {
                let name = store.own_playlist(&id).or_else(|| store.playlist(&id)).map(|list| list.title);
                name.unwrap_or_else(|| format!("Album or playlist {id}"))
            }
            Part::Songs(_) => "Songs with 1 star".into(),
        };
    }
    match serde_json::from_str(item) {
        Ok(Item::Song(id)) => store.song(&id, true).map_or_else(|| format!("Song {id}"), |song| song.title),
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
        if session.store().add_task(TaskKind::Details.name(), &written(&session.unknown())) {
            self.changed();
        }
    }
    /// Dislikes are a rating of 1 star from now on, or not any more. What was sent stays.
    pub fn rate_dislikes(&self, on: bool) {
        let Some(session) = self.open().session.clone().filter(|session| session.account().is_some()) else { return };
        let store = session.store();
        for task in store.tasks().iter().filter(|task| task.kind == TaskKind::Dislikes.name()) {
            store.set_task(task.id, Stage::Stopped);
        }
        if on {
            store.add_task(TaskKind::Dislikes.name(), &written(&store.disliked().into_iter().map(Item::Song).collect::<Vec<_>>()));
            store.add_task(TaskKind::Refresh.name(), &written(&[Part::Songs(0)]));
        }
        self.changed();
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
        look_at_library(&session, true);
        loop {
            let store = session.store();
            let next = store.tasks().into_iter().filter(|task| task.stage == Stage::Going);
            let next = next.filter_map(|task| Some((task.id, TaskKind::of(&task.kind)?))).next();
            let Some((id, kind)) = next else {
                self.tell(number, None, None);
                session.report_plays().await;
                if timeout(REFRESH, self.0.wake.notified()).await.is_err() {
                    look_at_library(&session, false);
                }
                continue;
            };
            self.tell(number, Some(id), None);
            // What the listener does goes first
            while session.is_busy() {
                sleep(POLITE).await;
            }
            let steps = store.next_steps(id, kind.batch());
            match kind.take(&session, &steps).await {
                Ok(Taken { problems, more }) => {
                    let finished: Vec<_> = steps.iter().map(|step| step.position).zip(problems).collect();
                    if store.finish_steps(id, &finished, &written(&more)) && kind == TaskKind::Refresh {
                        store.forget_task(id);
                    }
                    wait = SOON;
                    self.publish();
                    sleep(kind.gap()).await;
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

/// As steps.
fn written(items: &[impl Serialize]) -> Vec<String> {
    items.iter().filter_map(|item| serde_json::to_string(item).ok()).collect()
}
/// Copies the library if a server has it: the first time as something to be seen, then on the quiet. `closely`: also what takes long.
fn look_at_library(session: &Session, closely: bool) {
    let store = session.store();
    let is_first = store.kept(COPIED).is_none();
    let is_under_way = |task: &Saved| {
        matches!(TaskKind::of(&task.kind), Some(TaskKind::Library | TaskKind::Refresh))
            && matches!(task.stage, Stage::Going | Stage::Paused)
    };
    if session.account().is_none() || store.tasks().iter().any(is_under_way) {
        return;
    }
    let mut parts = vec![Part::Playlists, Part::Starred, Part::Artists, Part::Albums(0)];
    if closely || is_first {
        parts.push(Part::Songs(0));
    }
    let kind = if is_first { TaskKind::Library } else { TaskKind::Refresh };
    if store.add_task(kind.name(), &written(&parts)) {
        store.keep(COPIED, Some(b"1"));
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
    let kind = TaskKind::of(&task.kind)?;
    let store = open.session.as_ref()?.store();
    let steps = u32::try_from(task.total.div_ceil(kind.batch())).unwrap_or(u32::MAX);
    Some(Task {
        id: TaskId::Own(task.id),
        kind,
        title: kind.title().into(),
        state,
        done: task.done,
        failed: task.failed,
        total: Some(task.total),
        problems: task.problems.into_iter().map(|(item, why)| Problem { what: describe(&item, store), why }).collect(),
        // One that is over in a moment needs no buttons
        controls: kind.gap().saturating_mul(steps) > Duration::from_secs(1),
        routine: kind == TaskKind::Refresh,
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
        kind: TaskKind::Components,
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
        assert!(since.elapsed() <= LATE + TaskKind::Details.gap() && task.failed == 1);
    }
}
