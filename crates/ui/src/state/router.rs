use avocado_innertube::Endpoint;
use gpui_kit::{Context, EventEmitter};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const HOME: &str = "FEmusic_home";
pub const LIBRARY: &str = "FEmusic_library_landing";
pub const EXPLORE: &str = "FEmusic_explore";

/// Something that fills the page.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Place {
    Browse {
        id: String,
        params: Option<String>,
        /// The country of the charts, for example.
        #[serde(default)]
        choice: Option<String>,
    },
    Search {
        query: String,
        params: Option<String>,
    },
}
impl Place {
    pub fn browse(id: impl Into<String>) -> Self {
        Self::Browse { id: id.into(), params: None, choice: None }
    }
    pub fn home() -> Self {
        Self::browse(HOME)
    }
    pub fn playlist(id: &str) -> Self {
        Self::browse(format!("VL{id}"))
    }
    /// Where an endpoint leads, unless it does something else.
    pub fn of(endpoint: &Endpoint) -> Option<Self> {
        match endpoint {
            Endpoint::Browse(e) => Some(Self::Browse { id: e.browse_id.clone(), params: e.params.clone(), choice: e.form_value.clone() }),
            Endpoint::Search(e) => Some(Self::Search { query: e.query.clone(), params: e.params.clone() }),
            _ => None,
        }
    }
    pub fn is_home(&self) -> bool {
        matches!(self, Self::Browse { id, .. } if id == HOME)
    }
    pub fn is_search(&self) -> bool {
        matches!(self, Self::Search { .. })
    }
    /// The playlist shown here.
    pub fn playlist_id(&self) -> Option<&str> {
        match self {
            Self::Browse { id, .. } => id.strip_prefix("VL"),
            Self::Search { .. } => None,
        }
    }
    pub fn request(&self) -> (&'static str, Value) {
        match self {
            Self::Browse { id, params, choice: None } => ("browse", json!({ "browseId": id, "params": params })),
            Self::Browse { id, params, choice: Some(choice) } => {
                ("browse", json!({ "browseId": id, "params": params, "formData": { "selectedValues": [choice] } }))
            }
            Self::Search { query, params } => ("search", json!({ "query": query, "params": params })),
        }
    }
}

/// Tells visits apart: the same place can be in the history twice.
pub type Visit = u64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Entry {
    visit: Visit,
    place: Place,
    /// The player page lies over it.
    watching: bool,
}

/// Where the listener is and was. Opening the player page is a step in the history too.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Router {
    entries: Vec<Entry>,
    at: usize,
    last: Visit,
}
/// The page that is open should show the list that this token stands for.
pub struct ReloadSections(pub String);
impl EventEmitter<ReloadSections> for Router {}

impl Router {
    pub fn at(place: Place) -> Self {
        Self { entries: vec![Entry { visit: 0, place, watching: false }], at: 0, last: 0 }
    }
    /// Forgets where the listener was. Visits are still counted on, so that none is taken for an older one.
    pub fn restart(&mut self, place: Place, cx: &mut Context<Self>) {
        self.last += 1;
        self.entries = vec![Entry { visit: self.last, place, watching: false }];
        self.at = 0;
        cx.notify();
    }
    /// For one that was read from somewhere.
    pub fn is_sound(&self) -> bool {
        self.at < self.entries.len() && self.entries.iter().all(|entry| entry.visit <= self.last)
    }
    fn current(&self) -> &Entry {
        &self.entries[self.at]
    }
    pub fn place(&self) -> &Place {
        &self.current().place
    }
    pub fn visit(&self) -> Visit {
        self.current().visit
    }
    /// Whether this visit was to the home page.
    pub fn was_home(&self, visit: Visit) -> bool {
        self.entries.iter().any(|entry| entry.visit == visit && entry.place.is_home())
    }
    pub fn watching(&self) -> bool {
        self.current().watching
    }
    pub fn can_go_back(&self) -> bool {
        self.at > 0
    }
    pub fn can_go_forward(&self) -> bool {
        self.at + 1 < self.entries.len()
    }

    fn push(&mut self, entry: Entry, cx: &mut Context<Self>) {
        self.entries.truncate(self.at + 1);
        self.entries.push(entry);
        self.at += 1;
        cx.notify();
    }
    pub fn go(&mut self, place: Place, cx: &mut Context<Self>) {
        if self.watching() || *self.place() != place {
            self.last += 1;
            self.push(Entry { visit: self.last, place, watching: false }, cx);
        }
    }
    pub fn back(&mut self, cx: &mut Context<Self>) {
        if self.can_go_back() {
            self.at -= 1;
            cx.notify();
        }
    }
    pub fn forward(&mut self, cx: &mut Context<Self>) {
        if self.can_go_forward() {
            self.at += 1;
            cx.notify();
        }
    }
    pub fn watch(&mut self, cx: &mut Context<Self>) {
        if !self.watching() {
            let entry = Entry { watching: true, ..self.current().clone() };
            self.push(entry, cx);
        }
    }
    /// Uncovers the page, which is still as it was.
    pub fn close_watch(&mut self, cx: &mut Context<Self>) {
        if self.watching() {
            // A sheet is only ever opened from the page beneath it
            self.back(cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AppContext, TestAppContext};

    use super::*;

    #[gpui_kit::test]
    fn the_player_page_is_a_step_over_the_page(cx: &mut TestAppContext) {
        let router = cx.new(|_| Router::at(Place::home()));
        router.update(cx, |router, cx| {
            router.go(Place::browse(EXPLORE), cx);
            let visit = router.visit();
            router.watch(cx);
            router.watch(cx);
            assert!(router.watching());
            assert_eq!(router.visit(), visit, "the page beneath stays loaded");
            router.close_watch(cx);
            assert_eq!((router.watching(), router.visit()), (false, visit));
            assert!(router.can_go_forward());
            router.back(cx);
            assert!(router.place().is_home());
        });
    }

    #[gpui_kit::test]
    fn no_visit_is_counted_twice(cx: &mut TestAppContext) {
        let router = cx.new(|_| Router::at(Place::home()));
        router.update(cx, |router, cx| {
            router.go(Place::browse(EXPLORE), cx);
            let visit = router.visit();
            router.restart(Place::home(), cx);
            assert!(router.visit() > visit && !router.can_go_back() && !router.can_go_forward());
        });
    }

    #[gpui_kit::test]
    fn a_link_on_the_player_page_leaves_it(cx: &mut TestAppContext) {
        let router = cx.new(|_| Router::at(Place::home()));
        router.update(cx, |router, cx| {
            router.watch(cx);
            router.go(Place::home(), cx);
            assert!(!router.watching());
            router.back(cx);
            assert!(router.watching());
        });
    }

    #[gpui_kit::test]
    fn going_somewhere_new_forgets_what_was_ahead(cx: &mut TestAppContext) {
        let router = cx.new(|_| Router::at(Place::home()));
        router.update(cx, |router, cx| {
            router.go(Place::browse(EXPLORE), cx);
            router.back(cx);
            router.go(Place::browse(LIBRARY), cx);
            assert!(!router.can_go_forward());
            router.go(Place::browse(LIBRARY), cx);
            router.back(cx);
            assert!(!router.can_go_back(), "the same place twice in a row is one step");
        });
    }
}
