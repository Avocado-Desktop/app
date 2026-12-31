//! Programs that aren't part of this one, since they have to keep up with YouTube: installed, updated and run from here.
//!
//! A resolver says where a song is, and a tool runs it. What there is, and how to run it, comes from the manifest.
mod install;
mod manifest;
mod run;

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, anyhow, bail};
use futures::future::join_all;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::watch;

use crate::{
    instance::{self, write_atomically},
    protocol::{Component, ComponentState, ComponentsCommand, ComponentsState},
};
pub use install::download;
pub use manifest::Archive;
use manifest::{About, Manifest, Start, Usage};
use run::Program;
pub use run::{Answer, Found};

pub const MANIFEST: &str = "https://github.com/Avocado-Desktop/components/releases/latest/download/manifest-v1.json";

const ANSWER_LIMIT: Duration = Duration::from_secs(30);
/// Downloads libraries.
const PREPARE_LIMIT: Duration = Duration::from_secs(600);
/// Between two updates, in seconds.
const DAY: u64 = 24 * 60 * 60;
/// When songs don't play, an update may be what is missing. Not looked for more often than this, in seconds.
const SOON: u64 = 10 * 60;
/// The listener has to find a password, and maybe a phone.
const HELPER_LIMIT: Duration = Duration::from_secs(30 * 60);
/// What a program needs to open a window.
const DESKTOP: [&str; 8] =
    ["DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "XDG_RUNTIME_DIR", "XDG_CURRENT_DESKTOP", "DBUS_SESSION_BUS_ADDRESS", "LANG", "PATH"];
const LOOK_AGAIN: Duration = Duration::from_secs(60 * 60);

/// Clones are the same.
#[derive(Clone)]
pub struct Components(Arc<Inner>);
struct Inner {
    folder: PathBuf,
    /// None: this source doesn't need any.
    manifest: Option<String>,
    given: Given,
    http: Client,
    inside: Mutex<Inside>,
    state: watch::Sender<Arc<ComponentsState>>,
    /// Held while anything is installed or switched.
    busy: tokio::sync::Mutex<()>,
}
#[derive(Default)]
struct Inside {
    record: Record,
    /// All that the last manifest listed, in its order.
    known: Vec<About>,
    /// Those that are only listed once they are there.
    optional: Vec<About>,
    /// The ids of those that others run in.
    dependencies: Vec<String>,
    /// What is happening to some of them, or went wrong.
    states: BTreeMap<String, ComponentState>,
    checking: bool,
    problem: Option<String>,
}

/// Tools by their ids that whoever packaged Avocado brings along. They aren't downloaded, for systems where a download wouldn't start.
type Given = BTreeMap<String, GivenTool>;
#[derive(Debug, Clone, Deserialize)]
struct GivenTool {
    version: String,
    /// An absolute path.
    program: String,
}
impl GivenTool {
    fn installed(&self, about: &About) -> Installed {
        let about = About { version: self.version.clone(), ..about.clone() };
        Installed { about, folder: String::new(), size: 0, kind: Kind::Tool { program: self.program.clone() } }
    }
}
fn given() -> Given {
    let Some(file) = instance::tools() else { return Given::new() };
    let tools = fs::read(&file).map_err(anyhow::Error::from).and_then(|json| Ok(serde_json::from_slice(&json)?));
    tools.unwrap_or_else(|error| {
        tracing::warn!("{}: {error}", file.display());
        Given::new()
    })
}

/// Kept on disk.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    automatic: bool,
    /// Seconds since 1970.
    checked: Option<u64>,
    slots: Vec<Slot>,
}
impl Default for Record {
    fn default() -> Self {
        Self { automatic: true, checked: None, slots: vec![] }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Slot {
    current: Installed,
    previous: Option<Installed>,
    /// The listener went back from this version, so it isn't installed by itself again.
    refused: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Installed {
    #[serde(flatten)]
    about: About,
    /// In the folder of this component.
    folder: String,
    size: u64,
    kind: Kind,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Kind {
    Tool { program: String },
    Resolver(Usage),
    Helper(Start),
}
impl Installed {
    fn usage(&self) -> Option<&Usage> {
        match &self.kind {
            Kind::Resolver(usage) => Some(usage),
            Kind::Tool { .. } | Kind::Helper(_) => None,
        }
    }
}
impl Record {
    /// With every update of the package, given tools are somewhere else.
    fn settle(&mut self, given: &Given) {
        self.slots.retain_mut(|slot| match given.get(&slot.current.about.id) {
            Some(tool) => {
                *slot = Slot { current: tool.installed(&slot.current.about), previous: None, refused: None };
                true
            }
            // It was given, and has to be downloaded now
            None => !matches!(&slot.current.kind, Kind::Tool { program } if Path::new(program).is_absolute()),
        });
    }
    fn slot(&self, id: &str) -> Option<&Slot> {
        self.slots.iter().find(|slot| slot.current.about.id == id)
    }
    fn current(&self, id: &str) -> Option<&Installed> {
        self.slot(id).map(|slot| &slot.current)
    }
    /// With what runs them, in the order to ask them.
    fn ready(&self) -> impl Iterator<Item = (&Installed, &Usage, &Installed)> {
        self.slots.iter().filter_map(|slot| {
            let usage = slot.current.usage()?;
            Some((&slot.current, usage, self.current(&usage.tool)?))
        })
    }
    fn put(&mut self, new: Installed) {
        match self.slots.iter_mut().find(|slot| slot.current.about.id == new.about.id) {
            Some(slot) => {
                let old = std::mem::replace(&mut slot.current, new);
                // Going back to what was only installed again would be pointless
                if old.about.version != slot.current.about.version {
                    slot.previous = Some(old);
                }
                slot.refused = None;
            }
            None => self.slots.push(Slot { current: new, previous: None, refused: None }),
        }
    }
    fn go_back(&mut self, id: &str) -> bool {
        let Some(slot) = self.slots.iter_mut().find(|slot| slot.current.about.id == id) else { return false };
        let Some(previous) = slot.previous.take() else { return false };
        let left = std::mem::replace(&mut slot.current, previous);
        // Going back twice leads to where it was
        slot.refused = (slot.refused.as_ref() != Some(&slot.current.about.version)).then(|| left.about.version.clone());
        slot.previous = Some(left);
        true
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

/// Something that says where a song is.
pub struct Resolver {
    pub id: String,
    pub name: String,
    accepts: Vec<String>,
    program: Program,
    arguments: Vec<String>,
}
impl Resolver {
    pub fn accepts(&self, name: &str) -> bool {
        self.accepts.iter().any(|it| it == name)
    }
    /// Leaves out what this one may not see.
    pub async fn ask(&self, request: &Map<String, Value>) -> Result<Answer> {
        let may_see = |name: &String| name == "videoId" || self.accepts.contains(name);
        let request: Map<_, _> = request.iter().filter(|(name, _)| may_see(name)).map(|(k, v)| (k.clone(), v.clone())).collect();
        self.program.ask(&self.arguments, &Value::Object(request), ANSWER_LIMIT).await
    }
}

impl Components {
    /// `manifest`: where the list is, or none if the source doesn't need components.
    ///
    /// # Panics
    /// If the system offers no way to make TLS connections.
    pub fn open(folder: PathBuf, manifest: Option<String>) -> Self {
        Self::with(folder, manifest, given())
    }
    fn with(folder: PathBuf, manifest: Option<String>, given: Given) -> Self {
        let http = Client::builder().user_agent("Avocado").connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(30));
        let folder = std::path::absolute(&folder).unwrap_or(folder);
        let record = fs::read(folder.join("state.json")).ok();
        let mut record: Record = record
            .and_then(|json| serde_json::from_slice(&json).inspect_err(|error| tracing::warn!("Components start over: {error}")).ok())
            .unwrap_or_default();
        record.settle(&given);
        // Also after an update that was cut short
        for slot in &record.slots {
            tidy(&folder, slot);
        }
        let this = Self(Arc::new(Inner {
            folder,
            manifest,
            given,
            http: http.build().expect("TLS is available"),
            inside: Mutex::new(Inside { record, ..Inside::default() }),
            state: watch::Sender::default(),
            busy: tokio::sync::Mutex::default(),
        }));
        this.change(|_| ());
        this
    }
    /// Installs what is missing, and from then on what is new. Needs a tokio runtime.
    pub fn start(&self) {
        if self.0.manifest.is_none() {
            return;
        }
        let this = self.clone();
        // At once, for a song that is asked for right after
        let begin = this.change(|inside| {
            inside.checking = inside.record.automatic || inside.record.ready().next().is_none();
            inside.checking
        });
        tokio::spawn(async move {
            if begin {
                this.update(None).await;
            }
            loop {
                tokio::time::sleep(LOOK_AGAIN).await;
                if this.is_due(DAY) {
                    this.update(None).await;
                }
            }
        });
    }

    pub fn state(&self) -> watch::Receiver<Arc<ComponentsState>> {
        self.0.state.subscribe()
    }
    pub fn obey(&self, command: ComponentsCommand) {
        let this = self.clone();
        match command {
            ComponentsCommand::SetAutomatic(on) => {
                self.change(|inside| inside.record.automatic = on);
                self.save();
            }
            _ if self.0.manifest.is_none() => {}
            ComponentsCommand::Check => drop(tokio::spawn(async move { this.update(None).await })),
            ComponentsCommand::Install(id) => drop(tokio::spawn(async move { this.update(Some(id)).await })),
            ComponentsCommand::GoBack(id) => drop(tokio::spawn(async move {
                let _busy = this.0.busy.lock().await;
                this.change(|inside| {
                    if inside.record.go_back(&id) {
                        inside.states.remove(&id);
                    }
                });
                this.save();
            })),
        }
    }

    /// All that are installed, in the order to ask them. Waits for the first installation. Errors are fit to be shown.
    pub async fn resolvers(&self) -> Result<Vec<Resolver>, String> {
        for attempt in 0..2 {
            // Fails only while shutting down
            let _ = self.state().wait_for(|state| !state.getting_ready).await;
            let ready: Vec<_> = {
                let inside = self.inside();
                inside.record.ready().map(|(resolver, usage, tool)| self.resolver(resolver, usage, tool)).collect()
            };
            if !ready.is_empty() {
                return Ok(ready);
            }
            // It may have been offline when it started
            if attempt == 0 && self.0.manifest.is_some() {
                self.update(None).await;
            }
        }
        Err("What plays songs from YouTube could not be installed. See Settings.".into())
    }
    /// Runs a helper and returns what it said. Installs the newest first, or uses what is there if that can't be had. Errors are fit
    /// to be shown.
    pub async fn help(&self, id: &str) -> Result<Value, String> {
        // To its end, even if nobody waits for it any more
        let installing = tokio::spawn({
            let (this, id) = (self.clone(), id.to_owned());
            async move {
                let _busy = this.0.busy.lock().await;
                let updated = this.install_helper(&id).await;
                this.save();
                updated
            }
        });
        let updated = installing.await.unwrap_or_else(|_| Err(anyhow!("something went wrong")));
        let installed = {
            let inside = self.inside();
            let there = inside.record.current(id).and_then(|helper| {
                let Kind::Helper(start) = &helper.kind else { return None };
                Some((helper.clone(), start.clone(), inside.record.current(&start.tool)?.clone()))
            });
            match (there, updated) {
                (Some(there), _) => there,
                (None, Err(error)) => return Err(format!("The window for signing in could not be installed: {error:#}.")),
                (None, Ok(())) => return Err("The window for signing in could not be installed.".into()),
            }
        };
        let (helper, start, tool) = installed;
        let temporary = self.home(id).join("temporary");
        let _ = fs::remove_dir_all(&temporary);
        fs::create_dir_all(&temporary).map_err(|error| error.to_string())?;
        let _gone = Temporary(temporary.clone());
        let mut environment: BTreeMap<_, _> =
            DESKTOP.iter().filter_map(|name| Some((String::from(*name), std::env::var(name).ok()?))).collect();
        // What the session says it is may not be where this process is
        let kind = if environment.contains_key("WAYLAND_DISPLAY") { "wayland" } else { "x11" };
        environment.insert("XDG_SESSION_TYPE".into(), kind.into());
        // Chromium's own sandbox can't start inside of Flatpak's
        if instance::flatpak().is_some() {
            environment.insert("ELECTRON_DISABLE_SANDBOX".into(), "1".into());
        }
        environment.insert("HOME".into(), temporary.to_string_lossy().into_owned());
        let program = self.program(&helper.about, &helper.folder, environment, &tool, Some("avocado: "));
        let arguments: Vec<_> = start.run.iter().map(|text| text.replace("{temporary}", &temporary.to_string_lossy())).collect();
        let answer = program.run(&arguments, "", HELPER_LIMIT).await.map_err(|error| {
            tracing::warn!("{}: {error:#}", helper.about.name);
            format!("The window for signing in could not go on: {error:#}.")
        })?;
        // The error would quote it
        serde_json::from_str(answer.trim()).map_err(|_| "The window for signing in gave an answer of another shape.".into())
    }
    /// With what runs it.
    async fn install_helper(&self, id: &str) -> Result<()> {
        let manifest = self.fetch_manifest().await?;
        self.change(|inside| inside.optional = manifest.optional().cloned().collect());
        let helper = manifest.helpers.iter().find(|helper| helper.about.id == id).context("it isn’t listed")?;
        let tool = manifest.optional_tools.iter().find(|tool| tool.about.id == helper.start.tool).context("it isn’t listed")?;
        if self.wants(&tool.about, None) {
            self.take_over(self.install_tool(tool).await.inspect_err(|error| self.fail(&tool.about, error))?);
        }
        if self.wants(&helper.about, None) {
            let folder = self.unpack(&helper.about, &helper.archive).await.inspect_err(|error| self.fail(&helper.about, error))?;
            self.take_over(self.installed(&helper.about, folder, Kind::Helper(helper.start.clone())).await?);
        }
        Ok(())
    }
    /// Without a way back, since they are large.
    fn take_over(&self, new: Installed) {
        let slot = self.change(|inside| {
            let slot = Slot { current: new, previous: None, refused: None };
            inside.states.remove(&slot.current.about.id);
            inside.record.slots.retain(|old| old.current.about.id != slot.current.about.id);
            inside.record.slots.push(slot.clone());
            slot
        });
        tidy(&self.0.folder, &slot);
    }
    /// How it went with a song. A resolver that keeps failing would go unnoticed otherwise, since the next one steps in.
    pub fn report(&self, resolver: &Resolver, error: Option<&anyhow::Error>) {
        if let Some(error) = error {
            tracing::warn!("{}: {error:#}", resolver.name);
        }
        self.change(|inside| {
            let state = inside.states.get(&resolver.id);
            if matches!(state, None | Some(ComponentState::Failed(_))) {
                match error {
                    Some(error) => {
                        let reason = format!("It didn’t find the last song: {error:#}");
                        inside.states.insert(resolver.id.clone(), ComponentState::Failed(reason));
                    }
                    None => drop(inside.states.remove(&resolver.id)),
                }
            }
        });
        // YouTube may have changed something that was dealt with already
        if error.is_some() && self.is_due(SOON) {
            tracing::info!("Looking for updates of the components, since a song wasn't found");
            self.obey(ComponentsCommand::Check);
        }
    }
    fn is_due(&self, after: u64) -> bool {
        let inside = self.inside();
        inside.record.automatic && !inside.checking && inside.record.checked.is_none_or(|checked| now().saturating_sub(checked) >= after)
    }

    // Where things are

    fn home(&self, id: &str) -> PathBuf {
        self.0.folder.join(id)
    }
    fn resolver(&self, resolver: &Installed, usage: &Usage, tool: &Installed) -> Resolver {
        let environment = self.environment(&resolver.about, &resolver.folder, usage);
        let program = self.program(&resolver.about, &resolver.folder, environment, tool, None);
        let arguments = usage.run.iter().map(|text| self.fill(text, &resolver.about.id, &resolver.folder)).collect();
        Resolver { id: resolver.about.id.clone(), name: resolver.about.name.clone(), accepts: usage.accepts.clone(), program, arguments }
    }
    fn environment(&self, about: &About, folder: &str, usage: &Usage) -> BTreeMap<String, String> {
        usage.environment.iter().map(|(name, text)| (name.clone(), self.fill(text, &about.id, folder))).collect()
    }
    fn program(
        &self,
        about: &About,
        folder: &str,
        environment: BTreeMap<String, String>,
        tool: &Installed,
        only: Option<&'static str>,
    ) -> Program {
        let Kind::Tool { program } = &tool.kind else { unreachable!("only tools run others") };
        Program {
            name: about.name.clone(),
            path: self.home(&tool.about.id).join(&tool.folder).join("files").join(program),
            folder: self.home(&about.id).join(folder).join("files"),
            environment,
            only,
        }
    }
    fn fill(&self, text: &str, id: &str, folder: &str) -> String {
        let home = self.home(id);
        let (data, shared) = (home.join(folder).join("data"), home.join("shared"));
        text.replace("{data}", &data.to_string_lossy()).replace("{shared}", &shared.to_string_lossy())
    }

    // State

    fn inside(&self) -> MutexGuard<'_, Inside> {
        self.0.inside.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Changes something, and tells about it.
    fn change<T>(&self, change: impl FnOnce(&mut Inside) -> T) -> T {
        let mut inside = self.inside();
        let result = change(&mut inside);
        let Inside { record, known, optional, dependencies, states, checking, problem } = &*inside;
        // Before the first manifest, what is installed
        let installed = record.slots.iter().map(|slot| &slot.current.about).filter(|about| !known.iter().any(|it| it.id == about.id));
        // Those that are being installed. The others only confuse
        let coming = optional.iter().filter(|about| states.contains_key(&about.id) && record.slot(&about.id).is_none());
        let components = known.iter().chain(installed).chain(coming).map(|about| {
            let slot = record.slot(&about.id);
            let is = if slot.is_some() { ComponentState::Ready } else { ComponentState::Missing };
            Component {
                id: about.id.clone(),
                name: about.name.clone(),
                purpose: about.purpose.clone(),
                is_dependency: match slot {
                    Some(slot) => matches!(slot.current.kind, Kind::Tool { .. }),
                    None => dependencies.contains(&about.id),
                },
                version: slot.map(|slot| slot.current.about.version.clone()),
                previous: slot.and_then(|slot| Some(slot.previous.as_ref()?.about.version.clone())),
                size: slot.map(|slot| slot.current.size).filter(|_| !self.0.given.contains_key(&about.id)),
                is_given: self.0.given.contains_key(&about.id),
                state: states.get(&about.id).cloned().unwrap_or(is),
            }
        });
        let state = Arc::new(ComponentsState {
            used: self.0.manifest.is_some(),
            automatic: record.automatic,
            checking: *checking,
            checked: record.checked,
            problem: problem.clone(),
            getting_ready: *checking && record.ready().next().is_none(),
            components: components.collect(),
        });
        self.0.state.send_if_modified(|old| {
            let differs = *old != state;
            *old = state;
            differs
        });
        result
    }
    fn set(&self, id: &str, state: ComponentState) {
        self.change(|inside| inside.states.insert(id.to_owned(), state));
    }
    fn fail(&self, about: &About, error: &anyhow::Error) {
        tracing::warn!("{} {}: {error:#}", about.name, about.version);
        self.set(&about.id, ComponentState::Failed(format!("{error:#}")));
    }
    fn save(&self) {
        let json = serde_json::to_vec_pretty(&self.inside().record).unwrap_or_default();
        if let Err(error) = write_atomically(&self.0.folder.join("state.json"), &json) {
            tracing::error!("The components could not be written down: {error}");
        }
    }

    // Installing

    /// Installs what is missing or out of date, and `again` in any case.
    async fn update(&self, again: Option<String>) {
        let _busy = self.0.busy.lock().await;
        self.change(|inside| {
            inside.checking = true;
            inside.problem = None;
            inside.states.clear();
        });
        let manifest = self.fetch_manifest().await;
        let problem = match &manifest {
            Ok(manifest) => {
                self.change(|inside| {
                    inside.known = manifest.abouts().cloned().collect();
                    inside.optional = manifest.optional().cloned().collect();
                    inside.dependencies = manifest.dependencies().map(|about| about.id.clone()).collect();
                    // The words can change without a new version
                    for slot in &mut inside.record.slots {
                        let about = &mut slot.current.about;
                        if let Some(listed) = manifest.abouts().chain(manifest.optional()).find(|it| it.id == about.id) {
                            about.name.clone_from(&listed.name);
                            about.purpose.clone_from(&listed.purpose);
                        }
                    }
                });
                // Of the optional ones, only what the listener asks for. The others are updated before they are used
                for helper in
                    manifest.helpers.iter().filter(|it| again.as_ref().is_some_and(|id| [&it.about.id, &it.start.tool].contains(&id)))
                {
                    self.change(|inside| {
                        inside.record.slots.retain(|slot| Some(&slot.current.about.id) != again.as_ref());
                    });
                    let _ = self.install_helper(&helper.about.id).await;
                }
                join_all(manifest.tools.iter().map(|tool| self.update_group(manifest, tool, again.as_deref()))).await;
                self.follow(manifest);
                None
            }
            Err(error) => {
                tracing::warn!("The list of components: {error:#}");
                Some("The list of components could not be fetched. Check your connection.".to_owned())
            }
        };
        self.change(|inside| {
            if problem.is_none() {
                inside.record.checked = Some(now());
            }
            inside.checking = false;
            inside.problem = problem;
        });
        self.save();
    }
    async fn fetch_manifest(&self) -> Result<Manifest> {
        let url = self.0.manifest.as_ref().context("not used")?;
        let answer = self.0.http.get(url).timeout(Duration::from_secs(30)).send().await?.error_for_status()?;
        let manifest: Manifest = serde_json::from_slice(&answer.bytes().await?)?;
        if !manifest.is_sound() {
            bail!("it is not sound");
        }
        Ok(manifest)
    }
    /// Takes over the order, and removes what isn't listed any more. That finds songs until something listed can.
    fn follow(&self, manifest: &Manifest) {
        let order: Vec<_> = manifest.abouts().chain(manifest.optional()).map(|about| &about.id).collect();
        let place = |slot: &Slot| order.iter().position(|id| **id == slot.current.about.id);
        let gone: Vec<_> = self.change(|inside| {
            let replaced = inside.record.ready().any(|(resolver, ..)| manifest.resolvers.iter().any(|it| it.about.id == resolver.about.id));
            let is_gone = |slot: &Slot| place(slot).is_none() && (replaced || slot.current.usage().is_none());
            let gone = inside.record.slots.extract_if(.., |slot| is_gone(slot)).collect();
            inside.record.slots.sort_by_key(place);
            gone
        });
        for slot in gone {
            let _ = fs::remove_dir_all(self.home(&slot.current.about.id));
        }
    }

    fn wants(&self, about: &About, again: Option<&str>) -> bool {
        let inside = self.inside();
        let version = self.0.given.get(&about.id).map_or(&about.version, |tool| &tool.version);
        let is_new = |slot: &Slot| slot.current.about.version != *version && slot.refused.as_ref() != Some(version);
        again == Some(&about.id) || inside.record.slot(&about.id).is_none_or(is_new)
    }
    /// A tool with all that it runs. They are switched to together, once a song was found with them.
    async fn update_group(&self, manifest: &Manifest, tool: &manifest::Tool, again: Option<&str>) {
        let mut ready = vec![];
        let mut new_tool = None;
        if self.wants(&tool.about, again) {
            match self.install_tool(tool).await {
                Ok(installed) => new_tool = Some(installed),
                Err(error) => self.fail(&tool.about, &error),
            }
        }
        let old_tool = self.inside().record.current(&tool.about.id).cloned();
        let Some(with) = new_tool.clone().or_else(|| old_tool.clone()) else { return };
        let mut works = false;
        for resolver in manifest.resolvers.iter().filter(|it| it.usage.tool == tool.about.id) {
            let mut new = None;
            if self.wants(&resolver.about, again) {
                match self.install_resolver(resolver, &with).await {
                    Ok(installed) => new = Some(installed),
                    Err(error) => self.fail(&resolver.about, &error),
                }
            }
            let old = self.inside().record.current(&resolver.about.id).cloned();
            let Some(candidate) = new.clone().or_else(|| old.clone()) else { continue };
            // Without an old one there is nothing to lose
            let replaces = old.is_some() && old_tool.is_some();
            if replaces && (new.is_some() || new_tool.is_some()) {
                self.set(&resolver.about.id, ComponentState::Preparing);
                if let Err(error) = self.try_out(&candidate, &with, &manifest.trial).await {
                    // Whose fault it is can't be told
                    let about = if new.is_some() { &resolver.about } else { &tool.about };
                    self.change(|inside| inside.states.remove(&resolver.about.id));
                    self.fail(about, &error.context("The update doesn’t find songs, so the old version stays"));
                    if let Some(new) = new {
                        let _ = fs::remove_dir_all(self.home(&new.about.id).join(new.folder));
                    }
                    continue;
                }
            }
            works = true;
            ready.extend(new);
            if !matches!(self.inside().states.get(&resolver.about.id), Some(ComponentState::Failed(_))) {
                self.change(|inside| inside.states.remove(&resolver.about.id));
            }
        }
        match new_tool {
            Some(new) if works || old_tool.is_none() => ready.push(new),
            Some(new) => drop(fs::remove_dir_all(self.home(&new.about.id).join(new.folder))),
            None => {}
        }
        if ready.is_empty() {
            return;
        }
        let slots = self.change(|inside| {
            let ids: Vec<_> = ready.iter().map(|new| new.about.id.clone()).collect();
            for new in ready {
                tracing::info!("Installed {} {}", new.about.name, new.about.version);
                inside.states.remove(&new.about.id);
                inside.record.put(new);
            }
            ids.iter().filter_map(|id| inside.record.slot(id).cloned()).collect::<Vec<_>>()
        });
        self.save();
        for slot in &slots {
            tidy(&self.0.folder, slot);
        }
    }

    async fn install_tool(&self, tool: &manifest::Tool) -> Result<Installed> {
        if let Some(given) = self.0.given.get(&tool.about.id) {
            return Ok(given.installed(&tool.about));
        }
        let download = tool.download().context("It doesn’t exist for this kind of computer")?;
        let folder = self.unpack(&tool.about, &download.archive).await?;
        let files = self.home(&tool.about.id).join(&folder).join("files");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let program = files.join(&download.program);
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).context("the program is missing")?;
        }
        self.installed(&tool.about, folder, Kind::Tool { program: download.program.clone() }).await
    }
    async fn install_resolver(&self, resolver: &manifest::Resolver, tool: &Installed) -> Result<Installed> {
        let folder = self.unpack(&resolver.about, &resolver.archive).await?;
        self.set(&resolver.about.id, ComponentState::Preparing);
        let environment = self.environment(&resolver.about, &folder, &resolver.usage);
        let program = self.program(&resolver.about, &folder, environment, tool, None);
        let arguments: Vec<_> = resolver.prepare.iter().map(|text| self.fill(text, &resolver.about.id, &folder)).collect();
        let home = self.home(&resolver.about.id);
        if let Err(error) = program.run(&arguments, "", PREPARE_LIMIT).await {
            let _ = fs::remove_dir_all(home.join(&folder));
            return Err(error.context("Its libraries could not be installed"));
        }
        self.installed(&resolver.about, folder, Kind::Resolver(resolver.usage.clone())).await
    }
    /// Into a new folder, whose name is returned.
    async fn unpack(&self, about: &About, archive: &Archive) -> Result<String> {
        self.set(&about.id, ComponentState::Downloading(0));
        let home = self.home(&about.id);
        // Never one that is in use, even when it is the same version
        // Deno loses its way in folders with a tilde
        let folder = (0..).map(|n| format!("{}_{n}", about.version)).find(|name| !home.join(name).exists()).unwrap_or_default();
        let files = home.join(&folder).join("files");
        for it in [&files, &home.join(&folder).join("data"), &home.join("shared")] {
            fs::create_dir_all(it)?;
        }
        let progress = |percent| self.set(&about.id, ComponentState::Downloading(percent));
        match install::fetch(&self.0.http, archive, &files, progress).await {
            Ok(()) => Ok(folder),
            Err(error) => {
                let _ = fs::remove_dir_all(home.join(&folder));
                Err(error.context("It could not be downloaded"))
            }
        }
    }
    async fn installed(&self, about: &About, folder: String, kind: Kind) -> Result<Installed> {
        let home = self.home(&about.id);
        let measure = [home.join(&folder), home.join("shared")];
        let size = tokio::task::spawn_blocking(move || measure.iter().map(|it| install::size_of(it)).sum()).await?;
        Ok(Installed { about: about.clone(), folder, size, kind })
    }
    async fn try_out(&self, resolver: &Installed, tool: &Installed, trial: &Value) -> Result<()> {
        let usage = resolver.usage().context("not a resolver")?;
        let trial = trial.as_object().cloned().unwrap_or_default();
        match self.resolver(resolver, usage, tool).ask(&trial).await? {
            Answer::Found(_) => Ok(()),
            Answer::Unplayable { unplayable } => Err(anyhow!(unplayable)),
        }
    }
}

/// A folder that goes when this does.
struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            tracing::warn!("A folder for a while could not be removed: {error}");
        }
    }
}

/// Removes versions that nothing leads to any more.
fn tidy(folder: &Path, slot: &Slot) {
    let home = folder.join(&slot.current.about.id);
    let kept = [Some(&slot.current.folder), slot.previous.as_ref().map(|it| &it.folder)];
    for entry in fs::read_dir(home).into_iter().flatten().flatten() {
        let name = entry.file_name();
        if name != "shared" && !kept.iter().flatten().any(|folder| name == folder.as_str()) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// What to ask a resolver.
pub fn request(video_id: &str) -> Map<String, Value> {
    Map::from_iter([("videoId".to_owned(), json!(video_id))])
}

#[cfg(all(test, unix))]
mod tests;
