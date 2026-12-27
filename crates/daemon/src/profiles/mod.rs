//! Who listens. Each profile has a library, a queue and settings of its own; one is open at a time.
mod google;
mod key;
mod keyring;
mod registry;

use std::{fs, path::PathBuf, sync::Arc};

use anyhow::{Context, Result};
use avocado_innertube::{
    server::Server,
    youtube::{self, YouTube},
};
use serde_json::{Value, json};
use tokio::{
    sync::{Mutex, MutexGuard, broadcast::error::RecvError, watch},
    task::spawn_blocking,
};

use self::{
    google::Owner,
    key::Wrapped,
    registry::{Entry, Registry},
};
pub use self::{
    google::{Google, Site},
    key::Key,
    keyring::Keyring,
};
use crate::{
    backend::{Backend, Edit},
    instance::Paths,
    player::{Handle, QUEUE},
    protocol::{Color, Cover, NewLogin, Pin, Profile, ProfileKind, ProfileRequest, ProfilesState, SHORTEST_PIN},
    server::{Client, Login, Subsonic, Tried, YouTubeMusic},
    session::Session,
    settings::Choices,
    shelf::SongShelf,
    store::{self, Export, Store},
};

const FIRST: &str = "local";
/// Of an exported file.
const VERSION: u64 = 1;
const LONGEST_NAME: usize = 40;
/// In the profile, how its server knows the listener.
const LOGIN: &str = "login";
/// Whose that is, for a profile of Google's.
const OWNER: &str = "owner";
/// Stands for the server in the names of files. Which one it is, is nobody's business.
const SUBSONIC: &str = "subsonic";
const NOT_ENDED: &str = "The profile is deleted, but Google may still accept its sign-in. To end it, open your Google Account → Security → \
    Your devices.";
const NEEDS_PIN: &str = "This system can’t keep the key of a profile with an account, so it needs a PIN.";

/// Errors are fit to be shown.
type Answer<T = Value> = Result<T, String>;

pub struct Profiles {
    paths: Paths,
    server: Arc<dyn Server>,
    backend: Arc<Backend>,
    player: Handle,
    keyring: Option<Keyring>,
    google: Google,
    /// Held during a change, so that there is one at a time.
    open: Mutex<Open>,
    state: watch::Sender<Arc<ProfilesState>>,
}
struct Open {
    registry: Registry,
    /// What the files of the open profile are encrypted with.
    key: Option<Key>,
    cover: Option<Cover>,
    /// See [`ProfilesState`].
    account: Option<String>,
    has_keyring: bool,
}

fn unexpected(error: impl std::fmt::Display) -> String {
    tracing::error!("Profiles: {error:#}");
    error.to_string()
}

impl Profiles {
    /// Opens the last one, or makes the first.
    pub async fn start(
        paths: Paths,
        server: Arc<dyn Server>,
        backend: Arc<Backend>,
        player: Handle,
        keyring: Option<Keyring>,
        google: Google,
    ) -> Result<Arc<Self>> {
        let registry = match Registry::load(paths.profiles())? {
            Some(registry) => registry,
            None => {
                let first = Entry { id: FIRST.into(), ..Entry::new("Local".into(), Color::default(), ProfileKind::Local) };
                let store = Store::open(&paths.server(server.id(), None), &paths.profile(FIRST), None)?;
                adopt(&paths, &store);
                let registry = Registry::new(paths.profiles(), first);
                registry.save()?;
                registry
            }
        };
        let has_keyring = match &keyring {
            Some(keyring) => keyring.is_there().await,
            None => false,
        };
        let open = Mutex::new(Open { registry, key: None, cover: None, account: None, has_keyring });
        let this = Arc::new(Self { paths, server, backend, player, keyring, google, open, state: watch::Sender::default() });
        let mut open = this.open.lock().await;
        this.open_current(&mut open, None).await;
        this.publish(&open);
        drop(open);
        this.clone().follow();
        tokio::spawn(this.clone().keep_photos());
        Ok(this)
    }
    /// Tells when a login ended, whatever found that out.
    fn follow(self: Arc<Self>) {
        let mut edits = self.backend.edits();
        tokio::spawn(async move {
            loop {
                match edits.recv().await {
                    Ok(Edit::SignedOut) | Err(RecvError::Lagged(_)) => self.publish(&*self.open.lock().await),
                    Ok(_) => {}
                    Err(RecvError::Closed) => return,
                }
            }
        });
    }
    /// Looks up the picture of an account whenever its profile is opened, since it can change at any time.
    async fn keep_photos(self: Arc<Self>) {
        let (mut state, mut last) = (self.state(), None);
        loop {
            let seen = {
                let state = state.borrow_and_update();
                state.cover.is_none().then(|| state.current.clone())
            };
            if seen != last {
                last.clone_from(&seen);
                let session = self.backend.session().filter(|session| Some(&session.id) == seen.as_ref());
                let youtube = session.and_then(|session| Some(session.google()?.youtube().clone()));
                if let (Some(id), Some(youtube)) = (seen, youtube)
                    && let Some(photo) = youtube.photo().await
                {
                    let mut open = self.open.lock().await;
                    let entry = open.registry.get_mut(&id).filter(|entry| entry.photo.as_ref() != Some(&photo));
                    if let Some(entry) = entry {
                        entry.photo = Some(photo);
                        if let Err(error) = open.registry.save() {
                            unexpected(error);
                        }
                        self.publish(&open);
                    }
                }
            }
            if state.changed().await.is_err() {
                return;
            }
        }
    }
    /// Of the open one.
    fn youtube(&self) -> Option<YouTube> {
        Some(self.backend.session()?.google()?.youtube().clone())
    }
    pub fn state(&self) -> watch::Receiver<Arc<ProfilesState>> {
        self.state.subscribe()
    }
    fn publish(&self, open: &Open) {
        let describe = |entry: &Entry| Profile {
            id: entry.id.clone(),
            name: entry.name.clone(),
            color: entry.color,
            photo: entry.photo.clone(),
            has_pin: entry.key.is_some(),
            kind: entry.kind,
        };
        let state = ProfilesState {
            profiles: open.registry.profiles.iter().map(describe).collect(),
            current: open.registry.current().id.clone(),
            cover: open.cover.clone(),
            account: open.account.clone().filter(|_| open.cover.is_none()),
            signed_out: self.youtube().is_some_and(|youtube| youtube.has_ended()),
            has_keyring: open.has_keyring,
        };
        self.state.send_if_modified(|last| {
            let changed = **last != state;
            *last = Arc::new(state);
            changed
        });
    }

    pub async fn obey(&self, request: ProfileRequest) -> Answer {
        // Servers may take their time, in which everything else goes on
        let new = match &request {
            ProfileRequest::Connect { name, login, pin, anyway, .. } => {
                self.may_connect(&*self.open.lock().await, name, pin.as_ref())?;
                Some(Client::sign_in(login, *anyway).await?)
            }
            ProfileRequest::SignIn { login, anyway } => Some(self.sign_in_again(login, *anyway).await?),
            ProfileRequest::OpenGoogle => {
                return Ok(match self.google.sign_in().await? {
                    Some(channels) => json!({ "channels": channels }),
                    None => json!({ "cancelled": true }),
                });
            }
            ProfileRequest::CancelGoogle => {
                return Ok(noted(self.google.cancel().await));
            }
            ProfileRequest::OpenGoogleAgain => {
                let session = self.backend.unlocked().filter(|session| session.google().is_some());
                let id = session.ok_or("This profile has no account at Google.")?.id.clone();
                if self.google.sign_in().await?.is_none() {
                    return Ok(json!({ "cancelled": true }));
                }
                // Another one may have been opened meanwhile
                if self.backend.unlocked().is_none_or(|now| now.id != id) {
                    self.google.cancel().await;
                    return Err("This profile isn’t open any more.".into());
                }
                None
            }
            _ => None,
        };
        let new = match new {
            Some(Tried::WouldBeReadable) => return Ok(json!({ "readable": true })),
            Some(Tried::Works(login)) => Some(login),
            None => None,
        };
        let mut open = self.open.lock().await;
        let done = self.carry_out(&mut open, request, new).await;
        self.publish(&open);
        done
    }
    async fn carry_out(&self, open: &mut MutexGuard<'_, Open>, request: ProfileRequest, new: Option<Login>) -> Answer {
        match request {
            ProfileRequest::Open(id) => self.go_to(open, &id).await?,
            ProfileRequest::Lock => self.cover(open).await?,
            ProfileRequest::Unlock(pin) => self.unlock(open, &pin).await?,
            ProfileRequest::Create { name, color } => {
                let id = self.add(open, &name, color)?;
                self.go_to(open, &id).await?;
            }
            ProfileRequest::Import(file) => self.import(open, file).await?,
            ProfileRequest::Connect { name, color, pin, .. } => {
                let entry = Entry::new(self.name(open, &name, None)?, color, ProfileKind::Subsonic);
                let login = new.ok_or("There is no login.")?;
                self.connect(open, entry, move |store| write_login(store, &login), pin).await?;
            }
            ProfileRequest::ConnectGoogle { channel, name, color, pin } => {
                let entry = Entry::new(self.may_connect(open, &name, pin.as_ref())?, color, ProfileKind::Google);
                let (login, owner) = self.google.choose(channel)?;
                let write = move |store: &Store| {
                    write_google(store, &login);
                    store.keep(OWNER, serde_json::to_vec(&owner).ok().as_deref());
                };
                self.connect(open, entry, write, pin).await?;
                self.google.chosen();
            }
            // What is left concerns what is in the open one, or needs somebody who may see that
            _ if open.cover.is_some() => return Err("This profile is locked.".into()),
            ProfileRequest::Change { id, name, color } => {
                let name = self.name(open, &name, Some(&id))?;
                let entry = open.registry.get_mut(&id).ok_or("That profile is gone.")?;
                (entry.name, entry.color) = (name, color);
                open.registry.save().map_err(unexpected)?;
            }
            ProfileRequest::SignIn { .. } => {
                let session = self.backend.session().filter(|_| open.account.is_some()).ok_or("This profile has no account.")?;
                write_login(session.store(), &new.ok_or("There is no login.")?);
                drop(session);
                let key = open.key.clone();
                self.open_current(open, key).await;
            }
            ProfileRequest::OpenGoogleAgain => {
                let session = self.backend.session().filter(|session| session.google().is_some());
                let session = session.ok_or("This profile has no account at Google.")?;
                let owner = session.store().kept(OWNER).and_then(|json| serde_json::from_slice::<Owner>(&json).ok());
                let login = match owner.ok_or("This profile is damaged.".to_owned()).and_then(|owner| self.google.choose_again(&owner)) {
                    Ok(login) => login,
                    Err(reason) => {
                        let note = self.google.cancel().await;
                        return Err(note.map_or(reason.clone(), |note| format!("{reason} {note}")));
                    }
                };
                // Nothing of the old one may be written after this
                let (store, old) = (session.store().clone(), self.youtube());
                drop(session);
                self.player.change_session(None).await;
                write_google(&store, &login);
                drop(store);
                self.google.chosen();
                let key = open.key.clone();
                self.open_current(open, key).await;
                if let Some(old) = old.filter(|old| !old.has_ended()).and_then(|old| old.login()) {
                    return Ok(noted(google::end(self.google.youtube(old, Arc::new(|_| {}))).await));
                }
            }
            ProfileRequest::SignOut => self.backend.session().ok_or("This profile isn’t open.")?.sign_out().await?,
            // Dealt with before
            ProfileRequest::OpenGoogle | ProfileRequest::CancelGoogle => {}
            ProfileRequest::CountDislikes => {
                let session = self.backend.session().ok_or("This profile isn’t open.")?;
                return Ok(json!({ "count": session.store().disliked().len() }));
            }
            ProfileRequest::SetPin { old, new } => self.set_pin(open, old, new).await?,
            ProfileRequest::Delete(id) => return Ok(noted(self.delete(open, &id).await?)),
            ProfileRequest::Export => return self.export(open).await,
        }
        Ok(json!({}))
    }

    /// Without its key, one with a PIN stays closed.
    async fn open_current(&self, open: &mut Open, key: Option<Key>) {
        let entry = open.registry.current().clone();
        (open.key, open.cover, open.account) = (None, None, None);
        if entry.key.is_some() && key.is_none() {
            open.cover = Some(Cover::Pin);
            return self.player.change_session(None).await;
        }
        let key = match (key, &self.keyring) {
            (None, Some(keyring)) if entry.keyring => match keyring.get(&entry.id).await {
                Ok(key) => Some(key),
                Err(reason) => {
                    open.cover = Some(Cover::Problem(reason));
                    return self.player.change_session(None).await;
                }
            },
            (None, None) if entry.keyring => {
                open.cover = Some(Cover::Problem("The system’s keyring has the key of this profile, but it isn’t there.".into()));
                return self.player.change_session(None).await;
            }
            (key, _) => key,
        };
        let cache = self.cache(&entry, key.is_some());
        let (profile, with) = (self.paths.profile(&entry.id), key.clone());
        let store = spawn_blocking(move || Store::open(&cache, &profile, with.as_ref())).await;
        match store.map_err(Into::into).and_then(|store| store) {
            Ok(store) => {
                let session = match entry.kind {
                    ProfileKind::Local => Session::new(entry.id, self.server.clone(), Arc::new(store), self.backend.editor()),
                    ProfileKind::Subsonic => {
                        let Some(login) = store.kept(LOGIN).and_then(|json| serde_json::from_slice::<Login>(&json).ok()) else {
                            open.cover = Some(Cover::Problem("The login of this profile is damaged.".into()));
                            return self.player.change_session(None).await;
                        };
                        open.account = Some(match login.user.as_str() {
                            "" => login.host(),
                            user => format!("{user} on {}", login.host()),
                        });
                        let account = Arc::new(Subsonic::new(entry.id.clone(), login, self.paths.songs()));
                        Session::with_account(entry.id, account, Arc::new(store), self.backend.editor())
                    }
                    ProfileKind::Google => {
                        let Some(login) = google_login(&store) else {
                            open.cover = Some(Cover::Problem("The login of this profile is damaged.".into()));
                            return self.player.change_session(None).await;
                        };
                        let youtube::Channel { name, handle, .. } = &login.channel;
                        open.account = Some(if handle.is_empty() { name.clone() } else { format!("{name} ({handle})") });
                        let store = Arc::new(store);
                        let keep = Arc::new({
                            let store = store.clone();
                            move |login: &youtube::Login| write_google(&store, login)
                        });
                        let music = YouTubeMusic::signed_in(self.google.components(), self.google.youtube(login, keep), self.paths.songs());
                        Session::with_google(entry.id, Arc::new(music), store, self.backend.editor())
                    }
                };
                open.key = key;
                let session = session.with_shelf(SongShelf::new(self.backend.files().clone(), entry.key.is_none()));
                self.player.change_session(Some(Arc::new(session))).await;
            }
            Err(error) => {
                open.cover = Some(Cover::Problem(unexpected(error)));
                self.player.change_session(None).await;
            }
        }
    }
    /// Where the cache of a profile is. Those that aren't encrypted share one.
    fn cache(&self, entry: &Entry, encrypted: bool) -> PathBuf {
        match entry.kind {
            ProfileKind::Local => self.paths.server(self.server.id(), encrypted.then_some(entry.id.as_str())),
            ProfileKind::Subsonic => self.paths.server(SUBSONIC, Some(&entry.id)),
            // Its pages are for this account only
            ProfileKind::Google => self.paths.server(self.server.id(), Some(&entry.id)),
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
        let entry = Entry::new(name, color, ProfileKind::Local);
        let id = entry.id.clone();
        open.registry.profiles.push(entry);
        open.registry.save().map_err(unexpected)?;
        Ok(id)
    }
    /// Before one with a login is added. Returns its name.
    fn may_connect(&self, open: &Open, name: &str, pin: Option<&Pin>) -> Answer<String> {
        let name = self.name(open, name, None)?;
        check_pin(pin)?;
        if pin.is_none() && !open.has_keyring {
            return Err(NEEDS_PIN.into());
        }
        Ok(name)
    }
    /// Adds one for an account that was signed in to, and opens it. `write` puts the login into it.
    async fn connect(&self, open: &mut Open, mut entry: Entry, write: impl FnOnce(&Store), pin: Option<Pin>) -> Answer<()> {
        let key = Key::random();
        match (pin, &self.keyring) {
            (Some(pin), _) => entry.key = Some(wrap(&key, pin).await?),
            (None, Some(keyring)) => {
                keyring.put(&entry.id, &entry.name, &key).await?;
                entry.keyring = true;
            }
            (None, None) => return Err(NEEDS_PIN.into()),
        }
        let (cache, profile, with) = (self.cache(&entry, true), self.paths.profile(&entry.id), key.clone());
        let store = spawn_blocking(move || Store::open(&cache, &profile, Some(&with))).await;
        let written = store.map_err(Into::into).and_then(|store| store).map(|store| write(&store)).map_err(unexpected);
        let id = entry.id.clone();
        let last = std::mem::replace(&mut open.registry.last, id.clone());
        open.registry.profiles.push(entry.clone());
        if let Err(error) = written.and_then(|()| open.registry.save().map_err(unexpected)) {
            open.registry.last = last;
            open.registry.profiles.retain(|entry| entry.id != id);
            self.remove(&entry).await;
            return Err(error);
        }
        self.open_current(open, Some(key)).await;
        Ok(())
    }
    /// The listener's other things stay as they are, so it has to be the same account.
    async fn sign_in_again(&self, login: &NewLogin, anyway: bool) -> Answer<Tried> {
        let session = self.backend.unlocked().ok_or("This profile is locked.")?;
        let before = session.account().ok_or("This profile has no account.")?.login().user.to_lowercase();
        let tried = Client::sign_in(login, anyway).await?;
        if let Tried::Works(login) = &tried
            && !before.is_empty()
            && !login.user.is_empty()
            && login.user.to_lowercase() != before
        {
            return Err(format!("This profile belongs to “{before}”. Add another one for “{}”.", login.user));
        }
        // Another one may have been opened meanwhile
        if self.backend.unlocked().is_none_or(|now| now.id != session.id) {
            return Err("This profile isn’t open any more.".into());
        }
        Ok(tried)
    }
    /// Everything that is kept of one.
    async fn remove(&self, entry: &Entry) {
        store::remove(&self.paths.profile(&entry.id));
        store::remove(&self.cache(entry, true));
        if let Some(keyring) = self.keyring.as_ref().filter(|_| entry.keyring) {
            keyring.forget(&entry.id).await;
        }
    }

    async fn set_pin(&self, open: &mut Open, old: Option<Pin>, new: Option<Pin>) -> Answer<()> {
        let entry = open.registry.current().clone();
        check_pin(new.as_ref())?;
        let from = match (&entry.key, old) {
            (Some(_), Some(old)) => Some(self.key_for(open, &old).await?),
            (Some(_), None) => return Err("The current PIN is missing.".into()),
            (None, _) => open.key.clone(),
        };
        // A login is never left unencrypted
        let has_pin = new.is_some();
        let into_keyring = new.is_none() && entry.kind != ProfileKind::Local;
        // The same key goes on, wrapped in another PIN. So no file has to be written anew
        let to = (new.is_some() || into_keyring).then(|| from.clone().unwrap_or_else(Key::random));
        if let Some(key) = to.as_ref().filter(|_| into_keyring) {
            let keyring = self.keyring.as_ref().filter(|_| open.has_keyring).ok_or(NEEDS_PIN)?;
            keyring.put(&entry.id, &entry.name, key).await?;
        }
        let wrapped = match (&to, new) {
            (Some(key), Some(pin)) => Some(wrap(key, pin).await?),
            _ => None,
        };
        let write_down = |open: &mut Open, key: Option<Wrapped>| {
            if let Some(entry) = open.registry.get_mut(&entry.id) {
                entry.keyring = into_keyring;
                entry.key = key;
            }
            open.registry.save().map_err(unexpected)
        };
        // If this ends halfway, a file that isn't encrypted yet is found and finished later. One that can't be read any more
        // would be lost, so its key is written down before, and forgotten after
        if to.is_some() {
            write_down(open, wrapped)?;
        }
        if from != to
            && let Err(error) = self.change_key(from.clone(), to.clone()).await
        {
            write_down(open, entry.key.clone())?;
            return Err(error);
        }
        if to.is_none() {
            write_down(open, None)?;
        }
        open.key = to;
        if let Some(shelf) = self.backend.session().as_ref().and_then(|session| session.shelf()) {
            shelf.set_open(!has_pin);
        }
        if let Some(keyring) = self.keyring.as_ref().filter(|_| entry.keyring && !into_keyring) {
            keyring.forget(&entry.id).await;
        }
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

    /// The login of one, if that can be read now.
    async fn login_of(&self, open: &Open, entry: &Entry) -> Option<YouTube> {
        if open.registry.current().id == entry.id {
            return self.youtube();
        }
        let key = self.keyring.as_ref().filter(|_| entry.keyring)?.get(&entry.id).await.ok()?;
        let (cache, profile) = (self.cache(entry, true), self.paths.profile(&entry.id));
        let login = spawn_blocking(move || google_login(&Store::open(&cache, &profile, Some(&key)).ok()?)).await.ok()??;
        Some(self.google.youtube(login, Arc::new(|_| {})))
    }
    /// Ends a login first, and returns what the listener should know if that failed.
    async fn delete(&self, open: &mut Open, id: &str) -> Answer<Option<String>> {
        let entry = open.registry.get(id).ok_or("That profile is gone.")?.clone();
        if open.registry.profiles.len() == 1 {
            return Err("The only profile can’t be deleted.".into());
        }
        let note = match entry.kind {
            ProfileKind::Google => match self.login_of(open, &entry).await {
                Some(youtube) => youtube.sign_out().await.err(),
                None => Some(NOT_ENDED.into()),
            },
            _ => None,
        };
        if open.registry.current().id == id {
            // One without a PIN, so that there is something to go on with
            let others = || open.registry.profiles.iter().filter(|entry| entry.id != id);
            let next = others().find(|entry| entry.key.is_none()).or_else(|| others().next());
            let next = next.ok_or("The only profile can’t be deleted.")?.id.clone();
            self.go_to(open, &next).await?;
        }
        open.registry.profiles.retain(|entry| entry.id != id);
        open.registry.save().map_err(unexpected)?;
        self.remove(&entry).await;
        Ok(note)
    }

    async fn export(&self, open: &Open) -> Answer {
        let session = self.backend.session().ok_or("This profile isn’t open.")?;
        let entry = open.registry.current();
        if entry.kind != ProfileKind::Local {
            return Err("The library of this profile isn’t on this computer, so there is nothing to export.".into());
        }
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

        let mut entry = Entry::new(name, color, ProfileKind::Local);
        let id = entry.id.clone();
        let (cache, profile) = (self.cache(&entry, false), self.paths.profile(&id));
        let filled = spawn_blocking({
            let profile = profile.clone();
            move || anyhow::Ok(Store::open(&cache, &profile, None)?.import(&library)?)
        });
        if let Err(error) = filled.await.map_err(unexpected)? {
            store::remove(&profile);
            return Err(unexpected(error));
        }
        entry.name = self.name(open, &entry.name, None)?;
        open.registry.profiles.push(entry);
        self.go_to(open, &id).await?;
        // The file may say little more than ids
        self.backend.tasks().find_details();
        Ok(())
    }
}

fn check_pin(pin: Option<&Pin>) -> Answer<()> {
    if pin.is_some_and(|pin| pin.0.chars().count() < SHORTEST_PIN) {
        return Err(format!("A PIN needs at least {SHORTEST_PIN} digits or letters."));
    }
    Ok(())
}
async fn wrap(key: &Key, pin: Pin) -> Answer<Wrapped> {
    let key = key.clone();
    let wrapped = spawn_blocking(move || Wrapped::new(&key, &pin.0)).await.map_err(unexpected)?;
    wrapped.ok_or_else(|| "The PIN could not be set.".into())
}
fn write_login(store: &Store, login: &Login) {
    store.keep(LOGIN, serde_json::to_vec(login).ok().as_deref());
}

fn noted(note: Option<String>) -> Value {
    note.map_or_else(|| json!({}), |note| json!({ "note": note }))
}
fn write_google(store: &Store, login: &youtube::Login) {
    store.keep(LOGIN, serde_json::to_vec(login).ok().as_deref());
}
fn google_login(store: &Store) -> Option<youtube::Login> {
    serde_json::from_slice(&store.kept(LOGIN)?).ok()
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
