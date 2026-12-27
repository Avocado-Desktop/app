//! Who listens. Each profile has a library, a queue and settings of its own; one is open at a time.
mod key;
mod registry;

use std::{fs, sync::Arc};

use anyhow::{Context, Result};
use avocado_innertube::server::Server;
use serde_json::{Value, json};
use tokio::{
    sync::{Mutex, MutexGuard, watch},
    task::spawn_blocking,
};

pub use self::key::Key;
use self::{
    key::Wrapped,
    registry::{Entry, Registry},
};
use crate::{
    backend::Backend,
    instance::Paths,
    player::{Handle, QUEUE},
    protocol::{Color, Cover, Pin, Profile, ProfileRequest, ProfilesState, SHORTEST_PIN},
    session::Session,
    settings::Choices,
    store::{self, Export, Store},
};

const FIRST: &str = "local";
/// Of an exported file.
const VERSION: u64 = 1;
const LONGEST_NAME: usize = 40;

/// Errors are fit to be shown.
type Answer<T = Value> = Result<T, String>;

pub struct Profiles {
    paths: Paths,
    server: Arc<dyn Server>,
    backend: Arc<Backend>,
    player: Handle,
    /// Held during a change, so that there is one at a time.
    open: Mutex<Open>,
    state: watch::Sender<Arc<ProfilesState>>,
}
struct Open {
    registry: Registry,
    /// What the files of the open profile are encrypted with.
    key: Option<Key>,
    cover: Option<Cover>,
}

fn unexpected(error: impl std::fmt::Display) -> String {
    tracing::error!("Profiles: {error:#}");
    error.to_string()
}

impl Profiles {
    /// Opens the last one, or makes the first.
    pub async fn start(paths: Paths, server: Arc<dyn Server>, backend: Arc<Backend>, player: Handle) -> Result<Arc<Self>> {
        let registry = match Registry::load(paths.profiles())? {
            Some(registry) => registry,
            None => {
                let first =
                    Entry { id: FIRST.into(), name: "Local".into(), color: Color::default(), key: None, guesses: Default::default() };
                let store = Store::open(&paths.server(server.id(), None), &paths.profile(FIRST), None)?;
                adopt(&paths, &store);
                let registry = Registry::new(paths.profiles(), first);
                registry.save()?;
                registry
            }
        };
        let open = Mutex::new(Open { registry, key: None, cover: None });
        let this = Arc::new(Self { paths, server, backend, player, open, state: watch::Sender::default() });
        let mut open = this.open.lock().await;
        this.open_current(&mut open, None).await;
        this.publish(&open);
        drop(open);
        Ok(this)
    }
    pub fn state(&self) -> watch::Receiver<Arc<ProfilesState>> {
        self.state.subscribe()
    }
    fn publish(&self, open: &Open) {
        let describe =
            |entry: &Entry| Profile { id: entry.id.clone(), name: entry.name.clone(), color: entry.color, has_pin: entry.key.is_some() };
        let state = ProfilesState {
            profiles: open.registry.profiles.iter().map(describe).collect(),
            current: open.registry.current().id.clone(),
            cover: open.cover.clone(),
        };
        self.state.send_if_modified(|last| {
            let changed = **last != state;
            *last = Arc::new(state);
            changed
        });
    }

    pub async fn obey(&self, request: ProfileRequest) -> Answer {
        let mut open = self.open.lock().await;
        let done = self.carry_out(&mut open, request).await;
        self.publish(&open);
        done
    }
    async fn carry_out(&self, open: &mut MutexGuard<'_, Open>, request: ProfileRequest) -> Answer {
        match request {
            ProfileRequest::Open(id) => self.go_to(open, &id).await?,
            ProfileRequest::Lock => self.cover(open).await?,
            ProfileRequest::Unlock(pin) => self.unlock(open, &pin).await?,
            ProfileRequest::Create { name, color } => {
                let id = self.add(open, &name, color)?;
                self.go_to(open, &id).await?;
            }
            ProfileRequest::Import(file) => self.import(open, file).await?,
            // What is left concerns what is in the open one, or needs somebody who may see that
            _ if open.cover.is_some() => return Err("This profile is locked.".into()),
            ProfileRequest::Change { id, name, color } => {
                let name = self.name(open, &name, Some(&id))?;
                let entry = open.registry.get_mut(&id).ok_or("That profile is gone.")?;
                (entry.name, entry.color) = (name, color);
                open.registry.save().map_err(unexpected)?;
            }
            ProfileRequest::SetPin { old, new } => self.set_pin(open, old, new).await?,
            ProfileRequest::Delete(id) => self.delete(open, &id).await?,
            ProfileRequest::Export => return self.export(open).await,
        }
        Ok(json!({}))
    }

    /// Without its key, one with a PIN stays closed.
    async fn open_current(&self, open: &mut Open, key: Option<Key>) {
        let entry = open.registry.current().clone();
        open.key = None;
        open.cover = None;
        if entry.key.is_some() && key.is_none() {
            open.cover = Some(Cover::Pin);
            return self.player.change_session(None).await;
        }
        let cache = self.paths.server(self.server.id(), key.as_ref().map(|_| entry.id.as_str()));
        let (profile, with) = (self.paths.profile(&entry.id), key.clone());
        let store = spawn_blocking(move || Store::open(&cache, &profile, with.as_ref())).await;
        match store.map_err(Into::into).and_then(|store| store) {
            Ok(store) => {
                open.key = key;
                let session = Session::new(entry.id, self.server.clone(), Arc::new(store), self.backend.editor());
                self.player.change_session(Some(Arc::new(session))).await;
            }
            Err(error) => {
                open.cover = Some(Cover::Problem(unexpected(error)));
                self.player.change_session(None).await;
            }
        }
    }
    async fn go_to(&self, open: &mut Open, id: &str) -> Answer<()> {
        if open.registry.get(id).is_none() {
            return Err("That profile is gone.".into());
        }
        if open.registry.current().id == id && !matches!(open.cover, Some(Cover::Problem(_))) {
            return Ok(());
        }
        open.registry.last = id.into();
        open.registry.save().map_err(unexpected)?;
        self.open_current(open, None).await;
        Ok(())
    }
    async fn cover(&self, open: &mut Open) -> Answer<()> {
        if open.registry.current().key.is_none() {
            return Err("A profile without a PIN can’t be locked.".into());
        }
        if open.cover.is_none() {
            open.cover = Some(Cover::Pin);
            self.backend.set_locked(true);
            self.player.set_locked(true).await;
        }
        Ok(())
    }
    async fn unlock(&self, open: &mut Open, pin: &Pin) -> Answer<()> {
        if open.cover != Some(Cover::Pin) {
            return Ok(());
        }
        let key = self.key_for(open, pin).await?;
        if self.backend.session().is_some() {
            open.cover = None;
            self.backend.set_locked(false);
            self.player.set_locked(false).await;
        } else {
            self.open_current(open, Some(key)).await;
        }
        Ok(())
    }
    /// The key of the current one, if the PIN is right.
    async fn key_for(&self, open: &mut Open, pin: &Pin) -> Answer<Key> {
        let id = open.registry.current().id.clone();
        let entry = open.registry.get_mut(&id).ok_or("That profile is gone.")?;
        let wrapped = entry.key.clone().ok_or("This profile has no PIN.")?;
        let wait = entry.guesses.wait(store::now());
        if wait > 0 {
            let wait = if wait > 90 { format!("{} minutes", wait.div_ceil(60)) } else { format!("{wait} seconds") };
            return Err(format!("Too many wrong PINs. Try again in {wait}."));
        }
        // Counted before it is tried, so that ending the process in between is no way around it
        entry.guesses.add(store::now());
        open.registry.save().map_err(unexpected)?;
        let pin = pin.clone();
        let key = spawn_blocking(move || wrapped.open(&pin.0)).await.map_err(unexpected)?;
        if key.is_some()
            && let Some(entry) = open.registry.get_mut(&id)
        {
            entry.guesses = Default::default();
            open.registry.save().map_err(unexpected)?;
        }
        key.ok_or_else(|| "That PIN is wrong.".into())
    }

    fn name(&self, open: &Open, name: &str, of: Option<&str>) -> Answer<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("A profile needs a name.".into());
        }
        if name.chars().count() > LONGEST_NAME {
            return Err(format!("The name can have up to {LONGEST_NAME} characters."));
        }
        let mut others = open.registry.profiles.iter().filter(|entry| Some(entry.id.as_str()) != of);
        if others.any(|entry| entry.name.to_lowercase() == name.to_lowercase()) {
            return Err(format!("There already is a profile called “{name}”."));
        }
        Ok(name.into())
    }
    fn add(&self, open: &mut Open, name: &str, color: Color) -> Answer<String> {
        let name = self.name(open, name, None)?;
        let id = format!("{:016x}", rand::random::<u64>());
        open.registry.profiles.push(Entry { id: id.clone(), name, color, key: None, guesses: Default::default() });
        open.registry.save().map_err(unexpected)?;
        Ok(id)
    }

    async fn set_pin(&self, open: &mut Open, old: Option<Pin>, new: Option<Pin>) -> Answer<()> {
        let id = open.registry.current().id.clone();
        let had = open.registry.current().key.is_some();
        if new.as_ref().is_some_and(|pin| pin.0.chars().count() < SHORTEST_PIN) {
            return Err(format!("A PIN needs at least {SHORTEST_PIN} digits or letters."));
        }
        let from = if had { Some(self.key_for(open, &old.ok_or("The current PIN is missing.")?).await?) } else { None };
        // The same key goes on, wrapped in another PIN. So no file has to be written anew
        let to = new.as_ref().map(|_| from.clone().unwrap_or_else(Key::random));
        let wrapped = match (&to, new) {
            (Some(key), Some(pin)) => {
                let key = key.clone();
                let wrapped = spawn_blocking(move || Wrapped::new(&key, &pin.0)).await.map_err(unexpected)?;
                Some(wrapped.ok_or("The PIN could not be set.")?)
            }
            _ => None,
        };
        let write_down = |open: &mut Open, key: Option<Wrapped>| {
            if let Some(entry) = open.registry.get_mut(&id) {
                entry.key = key;
            }
            open.registry.save().map_err(unexpected)
        };
        // If this ends halfway, a file that isn't encrypted yet is found and finished later. One that can't be read any more
        // would be lost, so its key is written down before, and forgotten after
        let before = open.registry.current().key.clone();
        if to.is_some() {
            write_down(open, wrapped)?;
        }
        if from != to
            && let Err(error) = self.change_key(from.clone(), to.clone()).await
        {
            write_down(open, before)?;
            return Err(error);
        }
        if to.is_none() {
            write_down(open, None)?;
        }
        open.key = to;
        Ok(())
    }
    async fn change_key(&self, from: Option<Key>, to: Option<Key>) -> Answer<()> {
        let session = self.backend.session().ok_or("This profile isn’t open.")?;
        let (profile, server) = (self.paths.profile(&session.id), self.server.id());
        let own = self.paths.server(server, Some(&session.id));
        let cache = if to.is_some() { own.clone() } else { self.paths.server(server, None) };
        let goes = to.is_none();
        let store = session.store().clone();
        let changed = spawn_blocking(move || {
            store.change_key(&profile, from.as_ref(), to.as_ref(), &cache)?;
            if goes {
                store::remove(&own);
            }
            anyhow::Ok(())
        });
        changed.await.map_err(unexpected)?.map_err(unexpected)
    }

    async fn delete(&self, open: &mut Open, id: &str) -> Answer<()> {
        if open.registry.get(id).is_none() {
            return Err("That profile is gone.".into());
        }
        if open.registry.current().id == id {
            // One without a PIN, so that there is something to go on with
            let others = || open.registry.profiles.iter().filter(|entry| entry.id != id);
            let next = others().find(|entry| entry.key.is_none()).or_else(|| others().next());
            let next = next.ok_or("The only profile can’t be deleted.")?.id.clone();
            self.go_to(open, &next).await?;
        }
        open.registry.profiles.retain(|entry| entry.id != id);
        open.registry.save().map_err(unexpected)?;
        store::remove(&self.paths.profile(id));
        store::remove(&self.paths.server(self.server.id(), Some(id)));
        Ok(())
    }

    async fn export(&self, open: &Open) -> Answer {
        let session = self.backend.session().ok_or("This profile isn’t open.")?;
        let entry = open.registry.current();
        let store = session.store().clone();
        let library = spawn_blocking(move || store.export()).await.map_err(unexpected)?.map_err(unexpected)?;
        Ok(json!({ "avocado": VERSION, "server": self.server.id(), "name": entry.name, "color": entry.color, "library": library }))
    }
    async fn import(&self, open: &mut Open, file: Value) -> Answer<()> {
        const STRANGE: &str = "This file isn’t a library that Avocado exported.";
        match file["avocado"].as_u64() {
            Some(VERSION) if file["server"] == self.server.id() => {}
            Some(VERSION) => return Err("This library belongs to another music service.".into()),
            Some(_) => return Err("This file is from a newer Avocado.".into()),
            None => return Err(STRANGE.into()),
        }
        let library: Export = serde_json::from_value(file["library"].clone()).map_err(|error| {
            tracing::warn!("Importing: {error}");
            STRANGE
        })?;
        let wanted = file["name"].as_str().filter(|name| !name.trim().is_empty()).unwrap_or("Imported");
        let wanted: String = wanted.trim().chars().take(LONGEST_NAME - 4).collect();
        let names = std::iter::once(wanted.clone()).chain((2..).map(|number| format!("{wanted} {number}")));
        let name = names.take(open.registry.profiles.len() + 1).find(|name| self.name(open, name, None).is_ok()).unwrap_or(wanted);
        let color = serde_json::from_value(file["color"].clone()).unwrap_or_default();

        let id = format!("{:016x}", rand::random::<u64>());
        let (cache, profile) = (self.paths.server(self.server.id(), None), self.paths.profile(&id));
        let filled = spawn_blocking({
            let profile = profile.clone();
            move || anyhow::Ok(Store::open(&cache, &profile, None)?.import(&library)?)
        });
        if let Err(error) = filled.await.map_err(unexpected)? {
            store::remove(&profile);
            return Err(unexpected(error));
        }
        let name = self.name(open, &name, None)?;
        open.registry.profiles.push(Entry { id: id.clone(), name, color, key: None, guesses: Default::default() });
        self.go_to(open, &id).await?;
        // The file may say little more than ids
        self.backend.tasks().find_details();
        Ok(())
    }
}

/// From before there were profiles: the settings and the queue had files of their own.
fn adopt(paths: &Paths, store: &Store) {
    Choices::adopt(&paths.config, store);
    let file = paths.data.join("queue-live.json");
    let Ok(json) = fs::read(&file) else { return };
    if store.kept(QUEUE).is_none() {
        store.keep(QUEUE, Some(&json));
    }
    if let Err(error) = fs::remove_file(&file).context("removing the old queue") {
        tracing::warn!("{error:#}");
    }
}
