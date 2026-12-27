//! Which profiles there are. This file is readable without a PIN, so it holds only what the lock screen shows.
use std::{fs, io, path::PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::key::Wrapped;
use crate::{
    instance::write_atomically,
    protocol::{Color, ProfileKind},
};

/// Wrong guesses that cost nothing: everyone mistypes.
const FREE_GUESSES: u32 = 3;
/// Seconds to wait after the next one. It doubles each time.
const FIRST_WAIT: u64 = 5;
const LONGEST_WAIT: u64 = 15 * 60;

#[derive(Serialize, Deserialize)]
pub struct Registry {
    /// Opened at the next start.
    pub last: String,
    /// Never empty.
    pub profiles: Vec<Entry>,
    #[serde(skip)]
    path: PathBuf,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub color: Color,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo: Option<String>,
    #[serde(default)]
    pub kind: ProfileKind,
    /// With a PIN: the key that its files are encrypted with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<Wrapped>,
    /// The system's keyring has that key instead.
    #[serde(default)]
    pub keyring: bool,
    #[serde(default)]
    pub guesses: Guesses,
}
/// Wrong ones since the last right one. Written down, so that a restart doesn't forget them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Guesses {
    wrong: u32,
    /// When the last one was, in milliseconds since 1970.
    at: i64,
}
impl Guesses {
    pub fn add(&mut self, now: i64) {
        (self.wrong, self.at) = (self.wrong + 1, now);
    }
    /// Seconds until the next guess is allowed.
    pub fn wait(&self, now: i64) -> u64 {
        let Some(beyond) = self.wrong.checked_sub(FREE_GUESSES) else { return 0 };
        let wait = FIRST_WAIT.saturating_mul(1 << beyond.min(16)).min(LONGEST_WAIT);
        // By a clock that was set back, the last one is yet to come
        let passed = u64::try_from(now - self.at).unwrap_or(0) / 1000;
        wait.saturating_sub(passed)
    }
}

impl Entry {
    /// Of a new one.
    pub fn new(name: String, color: Color, kind: ProfileKind) -> Self {
        let id = format!("{:016x}", rand::random::<u64>());
        Self { id, name, color, photo: None, kind, key: None, keyring: false, guesses: Guesses::default() }
    }
}

impl Registry {
    /// None at the very first start.
    pub fn load(path: PathBuf) -> Result<Option<Self>> {
        let json = match fs::read(&path) {
            Ok(json) => json,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error).context("reading the list of profiles"),
        };
        // Starting over would lose the keys in it
        let read: Self = serde_json::from_slice(&json).with_context(|| format!("{} is damaged", path.display()))?;
        anyhow::ensure!(!read.profiles.is_empty(), "{} has no profiles", path.display());
        Ok(Some(Self { path, ..read }))
    }
    pub fn new(path: PathBuf, first: Entry) -> Self {
        Self { last: first.id.clone(), profiles: vec![first], path }
    }
    pub fn save(&self) -> Result<()> {
        write_atomically(&self.path, &serde_json::to_vec_pretty(self)?).context("writing the list of profiles")
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.profiles.iter().find(|entry| entry.id == id)
    }
    pub fn get_mut(&mut self, id: &str) -> Option<&mut Entry> {
        self.profiles.iter_mut().find(|entry| entry.id == id)
    }
    /// The last one, or any if that is gone.
    pub fn current(&self) -> &Entry {
        self.get(&self.last).unwrap_or(&self.profiles[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_wrong_guess_takes_longer() {
        let mut guesses = Guesses::default();
        let mut waits = vec![];
        for _ in 0..12 {
            guesses.add(1_000_000);
            waits.push(guesses.wait(1_000_000));
        }
        assert_eq!(waits, [0, 0, 5, 10, 20, 40, 80, 160, 320, 640, 900, 900]);
        assert_eq!(guesses.wait(1_000_000 + 899_000), 1);
        assert_eq!(guesses.wait(1_000_000 + 900_000), 0);
        assert_eq!(guesses.wait(0), 900, "setting the clock back doesn't help");
    }
}
