//! Lets a new window go on where the last one was closed. Only in memory: a fresh start is a fresh start.
use std::time::{Duration, SystemTime};

use bytes::Bytes;
use serde::Deserialize;
use serde_json::Value;

use crate::protocol::{Part, View};

/// After this long without a window its pages are out of date, and are fetched again.
const STALE: Duration = Duration::from_secs(3 * 60 * 60);

/// Tells pages apart, even two of the same place. The window counts them.
type Visit = u64;

#[derive(Debug, Default)]
pub struct Views {
    view: Option<View>,
    pages: Vec<Page>,
    /// By the clock on the wall, which goes on while the computer sleeps.
    closed: Option<SystemTime>,
}
#[derive(Debug)]
struct Page {
    visit: Visit,
    /// The page, and what was loaded at the end of its lists since, in this order.
    parts: Vec<(Option<String>, Bytes)>,
}

impl Views {
    /// An answer that a window is about to show. `continuation`: the part of the page that it stands for.
    pub fn keep(&mut self, visit: Visit, continuation: Option<String>, answer: Bytes) {
        let page = self.pages.iter_mut().find(|page| page.visit == visit);
        match (page, &continuation) {
            (Some(page), Some(_)) => page.parts.push((continuation, answer)),
            (Some(page), None) => page.parts = vec![(None, answer)],
            (None, None) => self.pages.push(Page { visit, parts: vec![(None, answer)] }),
            // Of a page that is gone
            (None, Some(_)) => {}
        }
    }
    pub fn update(&mut self, view: View) {
        self.pages.retain(|page| view.pages.contains(&page.visit));
        self.view = Some(view);
    }
    pub fn opened(&mut self) {
        self.closed = None;
    }
    pub fn closed(&mut self, now: SystemTime) {
        self.closed = Some(now);
    }

    pub fn view(&mut self, now: SystemTime) -> Option<&View> {
        if self.closed.is_some_and(|closed| now.duration_since(closed).is_ok_and(|away| away > STALE)) {
            self.pages.clear();
        }
        self.view.as_ref()
    }
    pub fn page(&self, visit: Visit) -> Option<Vec<(Option<String>, Bytes)>> {
        self.pages.iter().find(|page| page.visit == visit).map(|page| page.parts.clone())
    }
}
/// Outside of the lock, since pages can be large.
pub fn parts(kept: Vec<(Option<String>, Bytes)>) -> serde_json::Result<Vec<Part>> {
    let part = |(continuation, answer): (_, Bytes)| Ok(Part { continuation, answer: serde_json::from_slice::<Value>(&answer)? });
    kept.into_iter().map(part).collect()
}

/// Which page an answer is for, given beside the usual request.
#[derive(Debug, Deserialize)]
pub struct For {
    pub visit: Option<Visit>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(text: &'static str) -> Bytes {
        Bytes::from_static(text.as_bytes())
    }
    fn view(pages: &[Visit]) -> View {
        View { state: Value::Null, pages: pages.to_vec() }
    }

    #[test]
    fn keeps_pages_with_their_continuations_as_long_as_the_window_does() {
        let mut views = Views::default();
        views.keep(1, None, answer("1"));
        views.keep(1, Some("more".into()), answer("2"));
        views.keep(2, None, answer("3"));
        views.keep(3, Some("lost".into()), answer("4"));
        assert_eq!(views.page(1).unwrap(), [(None, answer("1")), (Some("more".into()), answer("2"))]);
        assert_eq!(views.page(3), None);
        // Fetched again, it starts over
        views.keep(1, None, answer("5"));
        assert_eq!(views.page(1).unwrap(), [(None, answer("5"))]);
        views.update(view(&[1]));
        assert!(views.page(1).is_some() && views.page(2).is_none());
    }

    #[test]
    fn pages_go_stale_while_no_window_is_open() {
        let mut views = Views::default();
        let start = SystemTime::now();
        views.keep(1, None, answer("1"));
        views.update(view(&[1]));
        // However long it was open
        assert!(views.view(start + 9 * STALE).is_some() && views.page(1).is_some());
        views.closed(start);
        assert!(views.view(start + STALE).is_some() && views.page(1).is_some());
        assert_eq!(views.view(start + STALE * 2), Some(&view(&[1])), "the place stays");
        assert_eq!(views.page(1), None);
    }
}
