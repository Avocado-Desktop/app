use std::{fs, path::PathBuf};

use gpui_kit::{AppContext, Context};
use serde::{Deserialize, Serialize};

use super::{EXPLORE, LIBRARY, Place};

/// What concerns only the window. The background process keeps its own settings.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub mini_guide: bool,
    pub start: StartPage,
    pub window: Option<WindowSize>,
    #[serde(skip)]
    file: Option<PathBuf>,
}
impl Prefs {
    pub fn load(file: PathBuf) -> Self {
        let saved = fs::read(&file).ok().and_then(|json| serde_json::from_slice(&json).ok());
        Self { file: Some(file), ..saved.unwrap_or_default() }
    }
    pub fn change(&mut self, change: impl FnOnce(&mut Self), cx: &mut Context<Self>) {
        change(self);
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

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowSize {
    /// While it isn't maximized.
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

/// The page that a new window shows, unless it can go on where the last one was closed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartPage {
    #[default]
    Home,
    Explore,
    Library,
}
impl StartPage {
    pub const ALL: [Self; 3] = [Self::Home, Self::Explore, Self::Library];

    pub fn name(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Explore => "Explore",
            Self::Library => "Library",
        }
    }
    pub fn place(self) -> Place {
        match self {
            Self::Home => Place::home(),
            Self::Explore => Place::browse(EXPLORE),
            Self::Library => Place::browse(LIBRARY),
        }
    }
}
