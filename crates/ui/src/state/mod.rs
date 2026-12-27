//! What the whole window shares. Each part is an entity that announces its own changes.
mod components;
mod library;
mod notices;
mod package;
mod player;
mod position;
mod prefs;
mod profiles;
mod router;
mod tasks;

use gpui_kit::{App, AppContext, Entity, Global, SharedString};

pub use components::Components;
pub use library::{Library, LibraryEvent, like_button_of, press};
pub use notices::Notices;
pub use package::Package;
pub use player::{Item, Player, PlayerEvent};
pub use position::{PagePosition, Position, Restored};
pub use prefs::{Prefs, START_PAGES, WindowSize, page_name, place_of};
pub use profiles::{Profiles, ProfilesEvent, request};
pub use router::{EXPLORE, LIBRARY, Place, ReloadSections, Router, Visit};
pub use tasks::{TaskFinished, Tasks};

use crate::net::Api;

#[derive(Clone)]
pub struct Stores {
    pub api: Api,
    pub router: Entity<Router>,
    pub player: Entity<Player>,
    pub library: Entity<Library>,
    pub components: Entity<Components>,
    pub package: Entity<Package>,
    pub tasks: Entity<Tasks>,
    pub notices: Entity<Notices>,
    pub prefs: Entity<Prefs>,
    pub profiles: Entity<Profiles>,
}
impl Global for Stores {}

impl Stores {
    pub fn install(api: Api, prefs: Prefs, restored: &Restored, cx: &mut App) {
        let last = restored.position.as_ref();
        let router = last.map_or_else(|| Router::at(place_of(restored.start)), |last| last.router.clone());
        let ratings = last.map(|last| last.ratings.clone()).unwrap_or_default();
        let stores = Self {
            router: cx.new(|_| router),
            player: cx.new(|cx| Player::new(api.clone(), cx)),
            library: cx.new(|_| Library::new(ratings)),
            components: cx.new(|_| Components::default()),
            package: cx.new(|_| Package::default()),
            tasks: cx.new(|_| Tasks::default()),
            notices: cx.new(|_| Notices::default()),
            prefs: cx.new(|_| prefs),
            profiles: cx.new(|_| Profiles::new(restored.profiles.clone())),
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
