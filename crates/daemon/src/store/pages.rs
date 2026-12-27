use std::{
    io::{Read, Write},
    time::Duration,
};

use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use super::{Store, now};

/// Of compressed pages, in each of the two files.
const LIMIT: i64 = 200 << 20;

/// Whose page it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shelf {
    /// The same for everyone.
    Shared,
    /// Made for this listener.
    Personal,
}

impl Store {
    fn on<T>(&self, shelf: Shelf, act: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Option<T> {
        let done = match shelf {
            Shelf::Shared => act(&self.cache()),
            Shelf::Personal => act(&self.profile()),
        };
        done.inspect_err(|error| tracing::warn!("Kept pages: {error}")).ok()
    }

    /// A page, and how old it is.
    pub fn page(&self, shelf: Shelf, key: &str) -> Option<(Value, Duration)> {
        let query = "SELECT stored, body FROM page WHERE key = ?1";
        let read = |connection: &Connection| connection.query_row(query, [key], |row| Ok((row.get(0)?, row.get(1)?))).optional();
        let (stored, body): (i64, Vec<u8>) = self.on(shelf, read)??;
        let mut json = Vec::new();
        GzDecoder::new(&body[..]).read_to_end(&mut json).ok()?;
        // By a clock that was set back it would be from the future
        let age = u64::try_from(now() - stored).map_or(Duration::MAX, Duration::from_millis);
        Some((serde_json::from_slice(&json).ok()?, age))
    }
    pub fn keep_page(&self, shelf: Shelf, key: &str, page: &Value) {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        let body = serde_json::to_writer(&mut encoder, page).map_err(std::io::Error::from).and_then(|()| {
            encoder.flush()?;
            encoder.finish()
        });
        let Ok(body) = body else { return };
        self.on(shelf, |connection| {
            connection.execute("REPLACE INTO page (key, stored, body) VALUES (?1, ?2, ?3)", params![key, now(), body])
        });
    }

    /// Has what the listener's pages show asked for again. They stay for when that fails.
    pub fn expire_pages(&self) {
        self.on(Shelf::Personal, |connection| connection.execute("UPDATE page SET stored = 0", []));
    }

    #[cfg(test)]
    pub fn age_pages(&self, by: Duration) {
        for shelf in [Shelf::Shared, Shelf::Personal] {
            self.on(shelf, |connection| {
                connection.execute("UPDATE page SET stored = stored - ?1", [i64::try_from(by.as_millis()).unwrap()])
            });
        }
    }

    /// Drops the oldest pages beyond the limit.
    pub(super) fn trim_pages(&self) {
        let sql = "DELETE FROM page WHERE key IN (
            SELECT key FROM (SELECT key, sum(length(body)) OVER (ORDER BY stored DESC, key) AS total FROM page) WHERE total > ?1
        )";
        for shelf in [Shelf::Shared, Shelf::Personal] {
            self.on(shelf, |connection| connection.execute(sql, [LIMIT]));
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{super::tests::store, *};

    #[test]
    fn pages_come_back_as_they_were_and_from_their_own_shelf() {
        let (_home, store) = store();
        let page = json!({ "z": [1, null, "ü"], "a": 2.5 });
        store.keep_page(Shelf::Shared, "browse x", &page);
        let (read, age) = store.page(Shelf::Shared, "browse x").unwrap();
        assert_eq!(read.to_string(), page.to_string());
        assert!(age < Duration::from_secs(5));
        assert!(store.page(Shelf::Personal, "browse x").is_none());
        store.keep_page(Shelf::Shared, "browse x", &json!({}));
        assert_eq!(store.page(Shelf::Shared, "browse x").unwrap().0, json!({}));
    }

    #[test]
    fn the_oldest_pages_go_first() {
        let (_home, store) = store();
        let big = |stored: i64| {
            let sql = "INSERT INTO page (key, stored, body) VALUES (?1, ?1, zeroblob(?2))";
            store.on(Shelf::Shared, |connection| connection.execute(sql, [stored, LIMIT * 2 / 5])).unwrap();
        };
        [2, 3, 1].into_iter().for_each(big);
        store.trim_pages();
        let left: i64 = store.on(Shelf::Shared, |c| c.query_row("SELECT sum(stored) FROM page", [], |row| row.get(0))).unwrap();
        assert_eq!(left, 5);
    }
}
