//! What the whole window shares. Each part is an entity that announces its own changes.
mod components;
mod library;
mod notices;
mod player;
mod position;
mod prefs;
mod router;

use gpui_kit::{App, AppContext, Entity, Global, SharedString};

pub use components::Components;
pub use library::{Library, LibraryEvent, like_button_of, press};
pub use notices::Notices;
pub use player::{Item, Player, PlayerEvent};
pub use position::{PagePosition, Position, Restored};
pub use prefs::{Prefs, StartPage, WindowSize};
pub use router::{EXPLORE, LIBRARY, Place, Router, Visit};

use crate::net::Api;

#[derive(Clone)]
pub struct Stores {
    pub api: Api,
    pub router: Entity<Router>,
    pub player: Entity<Player>,
    pub library: Entity<Library>,
    pub components: Entity<Components>,
    pub notices: Entity<Notices>,
    pub prefs: Entity<Prefs>,
}
impl Global for Stores {}

impl Stores {
    /// `last`: where the last window was.
    pub fn install(api: Api, prefs: Prefs, last: Option<&Position>, cx: &mut App) {
        let router = last.map_or_else(|| Router::at(prefs.start.place()), |last| last.router.clone());
        let ratings = last.map(|last| last.ratings.clone()).unwrap_or_default();
        let stores = Self {
            router: cx.new(|_| router),
            player: cx.new(|cx| Player::new(api.clone(), cx)),
            library: cx.new(|_| Library::new(ratings)),
            components: cx.new(|_| Components::default()),
            notices: cx.new(|_| Notices::default()),
            prefs: cx.new(|_| prefs),
            api,
        };
        cx.set_global(stores);
    }
}

pub fn stores(cx: &App) -> &Stores {
    cx.global()
}

/// Says something at the bottom of the window for a moment.
pub fn toast(text: impl Into<SharedString>, cx: &mut App) {
    let text = text.into();
    stores(cx).notices.clone().update(cx, |notices, cx| notices.show(text, cx));
}
