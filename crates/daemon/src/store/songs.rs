//! Which songs are on the disk.
use std::time::Duration;

use rusqlite::{OptionalExtension, params};

use super::{Store, now};
use crate::shelf::Entry;

/// Nothing is asked for that is older.
const LONGEST: Duration = Duration::from_secs(60 * 24 * 60 * 60);

fn before(age: Duration) -> i64 {
    now().saturating_sub(i64::try_from(age.as_millis()).unwrap_or(i64::MAX))
}

impl Store {
    pub fn kept_song(&self, id: &str, lasts: Duration) -> Option<Entry> {
        let sql = "SELECT entry FROM kept_song WHERE id = ?1 AND stored > ?2";
        let read = self.cache().query_row(sql, params![id, before(lasts)], |row| row.get::<_, String>(0)).optional();
        let entry = read.inspect_err(|error| tracing::error!("Reading what song is where: {error}")).ok()??;
        serde_json::from_str(&entry).ok()
    }
    pub fn keep_song(&self, id: &str, entry: &Entry) {
        let entry = serde_json::to_string(entry).unwrap_or_default();
        let written = self.cache().execute("REPLACE INTO kept_song (id, entry, stored) VALUES (?1, ?2, ?3)", params![id, entry, now()]);
        if let Err(error) = written {
            tracing::error!("Keeping what song is where: {error}");
        }
    }
    pub fn forget_song(&self, id: &str) {
        // If this fails, it is only looked for again
        let _ = self.cache().execute("DELETE FROM kept_song WHERE id = ?1", [id]);
    }
    pub(super) fn trim_songs(&self) {
        let _ = self.cache().execute("DELETE FROM kept_song WHERE stored <= ?1", [before(LONGEST)]);
    }
}
