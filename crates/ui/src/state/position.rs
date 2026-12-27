use std::sync::Arc;

use avocado_daemon::protocol::{Part, ProfilesState, StartPage, View};
use avocado_innertube::PageResponse;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Router, Visit, library::Ratings};

/// Where the listener is in the window. The background process keeps it, so that the next window can go on there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub router: Router,
    pub pages: Vec<PagePosition>,
    /// What is in the search field.
    pub search: String,
    /// Of the player page.
    pub tab: String,
    /// Newer than what the pages say.
    pub ratings: Ratings,
}
/// How far a page is scrolled.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PagePosition {
    pub visit: Visit,
    /// The topmost line: its block, and the first cell of it that is in a grid. Holds in a window of another size too.
    pub line: Option<(usize, usize)>,
    /// How much of that line is out of sight.
    pub offset: f32,
    /// Sideways, by block.
    pub shelves: Vec<(usize, f32)>,
}
impl Position {
    pub fn to_view(&self) -> View {
        let visits = self.pages.iter().map(|page| page.visit);
        // The current page may still be on its way
        View { state: json!(self), pages: visits.chain([self.router.visit()]).collect() }
    }
    pub fn of_view(view: View) -> Option<Self> {
        serde_json::from_value::<Self>(view.state).ok().filter(|position| position.router.is_sound())
    }
}

/// What a new window starts with.
#[derive(Default)]
pub struct Restored {
    /// Where the last one was closed.
    pub position: Option<Position>,
    /// The current page, unless it has to be fetched again.
    pub page: Option<Vec<Part<PageResponse>>>,
    pub start: StartPage,
    pub profiles: Arc<ProfilesState>,
}
