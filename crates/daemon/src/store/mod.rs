//! What is remembered: of a server, in a cache that can be deleted, and of the listener, in the file of their profile.
mod facts;
mod library;
mod pages;

use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use avocado_library::Marks;
use rusqlite::{Connection, OptionalExtension, params};

pub use facts::Facts;
pub use pages::Shelf;

/// Each brings the database one version further. Only ever add to these.
const CACHE: &[&str] = &[concat!(include_str!("facts.sql"), include_str!("pages.sql"))];
const PROFILE: &[&str] = &[concat!(include_str!("facts.sql"), include_str!("pages.sql"), include_str!("profile.sql"))];

pub struct Store {
    /// Of the server. Facts and pages that are the same for everyone.
    cache: Mutex<Connection>,
    profile: Mutex<Connection>,
    /// Follows the profile, for quick looks.
    marks: RwLock<Arc<Marks>>,
}

impl Store {
    /// Both files are made if need be.
    pub fn open(cache: &Path, profile: &Path) -> Result<Self> {
        let opened = open(cache, CACHE).or_else(|error| {
            tracing::warn!("The cache starts over: {error:#}");
            remove(cache);
            open(cache, CACHE)
        });
        let cache = opened.context("opening the cache")?;
        let profile = open(profile, PROFILE).context("opening the profile")?;
        let store = Self { cache: Mutex::new(cache), profile: Mutex::new(profile), marks: RwLock::default() };
        store.read_marks()?;
        store.trim_pages();
        Ok(store)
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

fn open(path: &Path, versions: &[&str]) -> Result<Connection> {
    fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    let mut connection = Connection::open(path)?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    let version: usize = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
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

/// With what SQLite keeps beside it.
fn remove(path: &Path) {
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
        Store::open(&home.path().join("servers/test.db"), &home.path().join("profiles/local.db")).unwrap()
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
        assert!(Store::open(&home.path().join("servers/test.db"), &profile).is_err());
        assert!(fs::read(&profile).unwrap().starts_with(b"not"));
    }

    #[test]
    fn a_newer_profile_is_left_alone() {
        let (home, store) = store();
        store.profile().pragma_update(None, "user_version", 1000).unwrap();
        drop(store);
        let error = Store::open(&home.path().join("servers/test.db"), &home.path().join("profiles/local.db")).err().unwrap();
        assert!(format!("{error:#}").contains("newer Avocado"));
    }
}
