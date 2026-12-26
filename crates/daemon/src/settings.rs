//! What is remembered between runs.
use std::{fs, path::PathBuf};

use serde::{Deserialize, Serialize};

use crate::protocol::Preferences;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub volume: f32,
    pub muted: bool,
    pub autoplay: bool,
    pub preferences: Preferences,
    #[serde(skip)]
    path: Option<PathBuf>,
}
impl Default for Settings {
    fn default() -> Self {
        Self { volume: 100., muted: false, autoplay: true, preferences: Preferences::default(), path: None }
    }
}
impl Settings {
    pub fn load(path: PathBuf) -> Self {
        let read = fs::read(&path).ok();
        let settings = read.and_then(|json| {
            serde_json::from_slice(&json).inspect_err(|error| tracing::warn!("Settings were unreadable, starting over: {error}")).ok()
        });
        Self { path: Some(path), ..settings.unwrap_or_default() }
    }
    pub fn save(&self) {
        let Some(path) = &self.path else { return };
        let json = serde_json::to_vec_pretty(self).unwrap_or_default();
        if let Err(error) = crate::instance::write_atomically(path, &json) {
            tracing::warn!("Settings could not be saved: {error}");
        }
    }
}
