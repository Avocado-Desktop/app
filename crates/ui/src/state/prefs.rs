use std::{fs, path::PathBuf};

use gpui_kit::{AppContext, Context};
use serde::{Deserialize, Serialize};

/// How this window was left. The background process keeps its own settings.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub mini_guide: bool,
    #[serde(skip)]
    file: Option<PathBuf>,
}
impl Prefs {
    pub fn load(file: PathBuf) -> Self {
        let saved = fs::read(&file).ok().and_then(|json| serde_json::from_slice(&json).ok());
        Self { file: Some(file), ..saved.unwrap_or_default() }
    }
    pub fn toggle_guide(&mut self, cx: &mut Context<Self>) {
        self.mini_guide = !self.mini_guide;
        cx.notify();
        let (Some(file), Ok(json)) = (self.file.clone(), serde_json::to_vec(self)) else { return };
        let written = cx.background_spawn(async move { avocado_daemon::instance::write_atomically(&file, &json) });
        cx.spawn(async move |_, _| {
            if let Err(error) = written.await {
                tracing::warn!("The window's settings could not be saved: {error}");
            }
        })
        .detach();
    }
}
