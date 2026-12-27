//! What is remembered: of a server, in a cache that can be deleted, and of the listener, in the file of their profile.
mod account;
mod export;
mod facts;
mod library;
mod pages;
mod songs;
mod tasks;

use std::{
    fs,
    io::Read,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use avocado_library::Marks;
use rusqlite::{Connection, OptionalExtension, params};

pub use account::Collected;
pub use export::Export;
pub use facts::Facts;
pub use pages::Shelf;
pub use tasks::{Saved, Stage, Step};

use crate::profiles::Key;

/// What every SQLite file begins with, unless it is encrypted.
const PLAIN: &[u8; 16] = b"SQLite format 3\0";

/// Each brings the database one version further. Only ever add to these.
const CACHE: &[&str] = &[concat!(include_str!("facts.sql"), include_str!("pages.sql")), include_str!("songs.sql")];
const PROFILE: &[&str] = &[
    concat!(include_str!("facts.sql"), include_str!("pages.sql"), include_str!("profile.sql")),
    include_str!("tasks.sql"),
    include_str!("account.sql"),
];

pub struct Store {
    /// Of the server. Facts and pages that are the same for everyone.
    cache: Mutex<Connection>,
    profile: Mutex<Connection>,
    /// Follows the profile, for quick looks.
    marks: RwLock<Arc<Marks>>,
}

impl Store {
    /// All files are made if need be. With a key, both are encrypted.
    pub fn open(cache: &Path, profile: &Path, key: Option<&Key>) -> Result<Self> {
        // First, since nothing may be written if it can't be read
        let profile = {
            heal(profile, key)?;
            open(profile, PROFILE, key).context("opening the profile")?
        };
        let cache = open_cache(cache, key)?;
        let store = Self { cache: Mutex::new(cache), profile: Mutex::new(profile), marks: RwLock::default() };
        store.read_marks()?;
        store.trim_pages();
        store.trim_songs();
        Ok(store)
    }

    /// Encrypts the profile, or the other way round. Its cache goes to another place: what is in the old one stays there, for others.
    pub fn change_key(&self, profile: &Path, from: Option<&Key>, to: Option<&Key>, cache: &Path) -> Result<()> {
        let mut open_profile = self.profile();
        // Closes the file for as long as it is rewritten
        *open_profile = Connection::open_in_memory()?;
        let converted = convert(profile, from, to);
        let key = if converted.is_ok() { to } else { from };
        *open_profile = open(profile, PROFILE, key).context("opening the profile again")?;
        converted?;
        *self.cache() = open_cache(cache, key)?;
        Ok(())
    }

    fn cache(&self) -> MutexGuard<'_, Connection> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn profile(&self) -> MutexGuard<'_, Connection> {
        self.profile.lock().unwrap_or_else(PoisonError::into_inner)
    }
    pub fn marks(&self) -> Arc<Marks> {
        self.marks.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Something of the profile that is one piece, such as its queue.
    pub fn kept(&self, key: &str) -> Option<Vec<u8>> {
        let read = self.profile().query_row("SELECT value FROM kept WHERE key = ?1", [key], |row| row.get(0)).optional();
        read.inspect_err(|error| tracing::error!("Reading {key}: {error}")).ok().flatten()
    }
    pub fn keep(&self, key: &str, value: Option<&[u8]>) {
        let profile = self.profile();
        let written = match value {
            Some(value) => profile.execute("REPLACE INTO kept (key, value) VALUES (?1, ?2)", params![key, value]),
            None => profile.execute("DELETE FROM kept WHERE key = ?1", [key]),
        };
        if let Err(error) = written {
            tracing::error!("Keeping {key}: {error}");
        }
    }
}

fn open_cache(path: &Path, key: Option<&Key>) -> Result<Connection> {
    let opened = open(path, CACHE, key).or_else(|error| {
        tracing::warn!("The cache starts over: {error:#}");
        remove(path);
        open(path, CACHE, key)
    });
    opened.context("opening the cache")
}

/// Before anything else is done with the file.
fn unlock(connection: &Connection, key: Option<&Key>) -> rusqlite::Result<()> {
    match key {
        Some(key) => connection.pragma_update(None, "key", key.for_sql()),
        None => Ok(()),
    }
}
fn version(connection: &Connection) -> rusqlite::Result<usize> {
    connection.query_row("PRAGMA user_version", [], |row| row.get(0))
}

fn open(path: &Path, versions: &[&str], key: Option<&Key>) -> Result<Connection> {
    fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    let mut connection = Connection::open(path)?;
    unlock(&connection, key)?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    let version = version(&connection)?;
    if version > versions.len() {
        bail!("{} was written by a newer Avocado", path.display());
    }
    for (step, sql) in versions.iter().enumerate().skip(version) {
        let change = connection.transaction()?;
        change.execute_batch(sql)?;
        change.pragma_update(None, "user_version", step + 1)?;
        change.commit()?;
    }
    Ok(connection)
}

/// Finishes what was interrupted: a profile that has a PIN, but whose file isn't encrypted yet.
fn heal(path: &Path, key: Option<&Key>) -> Result<()> {
    let is_plain = || {
        let mut start = [0; PLAIN.len()];
        fs::File::open(path).and_then(|mut file| file.read_exact(&mut start)).is_ok() && start == *PLAIN
    };
    if key.is_some() && is_plain() { convert(path, None, key).context("encrypting the profile") } else { Ok(()) }
}

/// Writes the file anew with another key, or none, and only replaces it once that can be read.
fn convert(path: &Path, from: Option<&Key>, to: Option<&Key>) -> Result<()> {
    let new = path.with_extension("new");
    remove(&new);
    let (version, tables) = {
        let old = Connection::open(path)?;
        unlock(&old, from)?;
        // Everything in one file, which can then be replaced in one go
        old.pragma_update(None, "journal_mode", "DELETE")?;
        let key = to.map(Key::for_sql).unwrap_or_default();
        old.execute("ATTACH DATABASE ?1 AS new KEY ?2", params![new.to_string_lossy(), key])?;
        old.query_row("SELECT sqlcipher_export('new')", [], |_| Ok(()))?;
        let version = version(&old)?;
        old.pragma_update(Some("new"), "user_version", version)?;
        let tables = count_rows(&old)?;
        old.execute_batch("DETACH DATABASE new")?;
        (version, tables)
    };
    {
        let new = Connection::open(&new)?;
        unlock(&new, to)?;
        let sound: String = new.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
        if sound != "ok" || self::version(&new)? != version || count_rows(&new)? != tables {
            bail!("the new file isn't the same");
        }
    }
    fs::rename(&new, path)?;
    Ok(())
}
fn count_rows(connection: &Connection) -> rusqlite::Result<Vec<(String, u64)>> {
    let mut tables = connection.prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")?;
    let names: Vec<String> = tables.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?;
    let count = |name: String| {
        let count = connection.query_row(&format!("SELECT count(*) FROM \"{name}\""), [], |row| row.get(0))?;
        Ok((name, count))
    };
    names.into_iter().map(count).collect()
}

/// With what SQLite keeps beside it.
pub fn remove(path: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        // Not all of them have to exist
        let _ = fs::remove_file(name);
    }
}

/// Milliseconds since 1970.
pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| i64::try_from(time.as_millis()).unwrap_or(i64::MAX))
}

#[cfg(test)]
pub mod tests {
    use tempfile::TempDir;

    use super::*;

    pub fn store() -> (TempDir, Store) {
        let home = tempfile::tempdir().unwrap();
        let store = reopen(&home);
        (home, store)
    }
    pub fn reopen(home: &TempDir) -> Store {
        Store::open(&home.path().join("servers/test.db"), &home.path().join("profiles/local.db"), None).unwrap()
    }

    #[test]
    fn a_broken_cache_starts_over_but_a_profile_is_never_touched() {
        let (home, store) = store();
        store.keep("queue", Some(b"songs"));
        drop(store);
        fs::write(home.path().join("servers/test.db"), "not a database, and long enough to be read as one").unwrap();
        assert_eq!(reopen(&home).kept("queue").unwrap(), b"songs");

        let profile = home.path().join("profiles/local.db");
        remove(&profile);
        fs::write(&profile, "not a database, and long enough to be read as one").unwrap();
        assert!(Store::open(&home.path().join("servers/test.db"), &profile, None).is_err());
        assert!(fs::read(&profile).unwrap().starts_with(b"not"));
    }

    #[test]
    fn a_newer_profile_is_left_alone() {
        let (home, store) = store();
        store.profile().pragma_update(None, "user_version", 1000).unwrap();
        drop(store);
        let error = Store::open(&home.path().join("servers/test.db"), &home.path().join("profiles/local.db"), None).err().unwrap();
        assert!(format!("{error:#}").contains("newer Avocado"));
    }

    /// Whether any of its files has this text, as anyone could find it.
    fn is_readable(home: &TempDir, text: &str) -> bool {
        let files = fs::read_dir(home.path().join("profiles")).unwrap().chain(fs::read_dir(home.path().join("servers")).unwrap());
        files.into_iter().any(|file| {
            let bytes = fs::read(file.unwrap().path()).unwrap();
            bytes.windows(text.len()).any(|part| part == text.as_bytes())
        })
    }

    #[test]
    fn a_key_hides_everything_and_can_be_taken_off() {
        let (home, store) = store();
        let (shared, own) = (home.path().join("servers/test.db"), home.path().join("servers/test.local.db"));
        let profile = home.path().join("profiles/local.db");
        let made = store.create_playlist("Secret wishes", "", &["a", "b"]).unwrap();
        store.keep("queue", Some(b"Secret queue"));
        let key = Key::random();
        store.change_key(&profile, None, Some(&key), &own).unwrap();
        // It goes on without being opened again
        store.keep_page(Shelf::Shared, "x", &"Secret page".into());
        assert_eq!(store.own_playlist_songs(&made), ["a", "b"]);
        assert!(!is_readable(&home, "Secret"));
        drop(store);
        assert!(!is_readable(&home, "Secret") && !is_readable(&home, "own_playlist"));
        for wrong in [None, Some(Key::random())] {
            assert!(Store::open(&shared, &profile, wrong.as_ref()).is_err());
        }

        let store = Store::open(&own, &profile, Some(&key)).unwrap();
        assert_eq!(store.own_playlist(&made).unwrap().title, "Secret wishes");
        assert!(store.page(Shelf::Shared, "x").is_some());
        store.change_key(&profile, Some(&key), None, &shared).unwrap();
        drop(store);
        assert_eq!(reopen(&home).kept("queue").unwrap(), b"Secret queue");
    }

    #[test]
    fn encrypting_that_was_interrupted_is_finished() {
        let (home, store) = store();
        store.keep("queue", Some(b"Secret queue"));
        drop(store);
        fs::write(home.path().join("profiles/local.new"), "half of it").unwrap();
        let (profile, key) = (home.path().join("profiles/local.db"), Key::random());
        let store = Store::open(&home.path().join("servers/test.local.db"), &profile, Some(&key)).unwrap();
        assert_eq!(store.kept("queue").unwrap(), b"Secret queue");
        assert!(!is_readable(&home, "Secret"));
    }
}
