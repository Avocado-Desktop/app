//! What is remembered between runs.
use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    protocol::{Preferences, StartPage},
    store::Store,
};

/// The name of [`Choices`] in the profile.
const CHOICES: &str = "settings";

/// Of this computer, whoever listens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub volume: f32,
    pub muted: bool,
    /// Without a window too.
    pub keep_playing: bool,
    pub cache_limit: u32,
    #[serde(skip)]
    path: Option<PathBuf>,
}
impl Default for Settings {
    fn default() -> Self {
        let Preferences { keep_playing, cache_limit, .. } = Preferences::default();
        Self { volume: 100., muted: false, keep_playing, cache_limit, path: None }
    }
}
impl Settings {
    pub fn load(path: PathBuf) -> Self {
        let read = fs::read(&path).ok();
        let json = read.and_then(|json| {
            let json = serde_json::from_slice::<Value>(&json);
            json.inspect_err(|error| tracing::warn!("Settings were unreadable, starting over: {error}")).ok()
        });
        let json = json.unwrap_or_default();
        // Where it was before there were profiles
        let old = json.pointer("/preferences/keep_playing").and_then(Value::as_bool);
        let is_old = json.get("keep_playing").is_none();
        let mut settings: Self = serde_json::from_value(json).unwrap_or_default();
        settings.keep_playing = old.filter(|_| is_old).unwrap_or(settings.keep_playing);
        Self { path: Some(path), ..settings }
    }
    pub fn save(&self) {
        let Some(path) = &self.path else { return };
        let json = serde_json::to_vec_pretty(self).unwrap_or_default();
        if let Err(error) = crate::instance::write_atomically(path, &json) {
            tracing::warn!("Settings could not be saved: {error}");
        }
    }
}

/// Of a profile.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    pub autoplay: bool,
    /// Except for `keep_playing` and `cache_limit`, which are in [`Settings`].
    pub preferences: Preferences,
}
impl Default for Choices {
    fn default() -> Self {
        Self { autoplay: true, preferences: Preferences::default() }
    }
}
impl Choices {
    pub fn load(store: &Store) -> Self {
        store.kept(CHOICES).and_then(|json| serde_json::from_slice(&json).ok()).unwrap_or_default()
    }
    pub fn save(&self, store: &Store) {
        store.keep(CHOICES, Some(&serde_json::to_vec(self).unwrap_or_default()));
    }
    /// From before there were profiles, when all of it was in the settings of this computer, and in those of the window.
    pub fn adopt(config: &Path, store: &Store) {
        let read = |name: &str| serde_json::from_slice::<Value>(&fs::read(config.join(name)).ok()?).ok();
        let Some(old) = read("settings.json") else { return };
        let mut choices: Self = serde_json::from_value(old).unwrap_or_default();
        let start = read("window.json").and_then(|window| serde_json::from_value::<StartPage>(window.get("start")?.clone()).ok());
        choices.preferences.start = start.unwrap_or_default();
        choices.save(store);
    }
}
