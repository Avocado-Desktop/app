//! What the listener did.
use std::sync::{Arc, PoisonError};

use avocado_library::{
    LikeStatus, Marks, Playlist, PlaylistAction, PlaylistKind, drawn,
    strings::{base36, trim},
};
use rusqlite::{Connection, OptionalExtension, Params, Row, Transaction, params};

use super::{Store, now};

/// Plays that are remembered.
const MAX_PLAYS: u32 = 20_000;

pub(super) fn column<T: rusqlite::types::FromSql, C: FromIterator<T>>(
    connection: &Connection,
    sql: &str,
    given: impl Params,
) -> rusqlite::Result<C> {
    connection.prepare_cached(sql)?.query_map(given, |row| row.get(0))?.collect()
}

impl Store {
    /// Reads from the profile. Failing would mean that the file is broken.
    pub(super) fn read<T: Default>(&self, act: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> T {
        act(&self.profile()).inspect_err(|error| tracing::error!("Reading the library: {error}")).unwrap_or_default()
    }
    /// All of it happens, or none.
    pub(super) fn change(&self, act: impl FnOnce(&Transaction) -> rusqlite::Result<bool>) -> bool {
        let changed = self.transact(act);
        if let Err(error) = self.read_marks() {
            tracing::error!("Reading the library: {error}");
        }
        changed
    }
    /// The same for what leaves the marks alone.
    pub(super) fn transact(&self, act: impl FnOnce(&Transaction) -> rusqlite::Result<bool>) -> bool {
        let changed = (|| {
            let mut profile = self.profile();
            let change = profile.transaction()?;
            let changed = act(&change)?;
            change.commit()?;
            Ok::<_, rusqlite::Error>(changed)
        })();
        changed.inspect_err(|error| tracing::error!("Changing the library: {error}")).unwrap_or_default()
    }
    pub(super) fn read_marks(&self) -> rusqlite::Result<()> {
        let marks = {
            let profile = self.profile();
            let mut ratings = profile.prepare_cached("SELECT video_id, liked FROM rating")?;
            Marks {
                ratings: ratings.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?,
                saved: column(&profile, "SELECT playlist_id FROM saved", [])?,
                subscribed: column(&profile, "SELECT artist_id FROM subscription", [])?,
                own: column(&profile, "SELECT id FROM own_playlist", [])?,
            }
        };
        *self.marks.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(marks);
        Ok(())
    }

    pub fn rate(&self, video_id: &str, status: LikeStatus) -> bool {
        self.change(|change| {
            match status {
                LikeStatus::Indifferent => change.execute("DELETE FROM rating WHERE video_id = ?1", [video_id])?,
                _ => change.execute(
                    "REPLACE INTO rating (video_id, liked, at) VALUES (?1, ?2, ?3)",
                    params![video_id, status == LikeStatus::Like, now()],
                )?,
            };
            Ok(true)
        })
    }
    /// A playlist or album.
    pub fn save(&self, playlist_id: &str, on: bool) -> bool {
        self.change(|change| {
            if on {
                change.execute("REPLACE INTO saved (playlist_id, at) VALUES (?1, ?2)", params![playlist_id, now()])?;
            } else {
                change.execute("DELETE FROM saved WHERE playlist_id = ?1", [playlist_id])?;
            }
            Ok(true)
        })
    }
    pub fn subscribe(&self, artist_ids: &[&str], on: bool) -> bool {
        self.change(|change| {
            for id in artist_ids {
                if on {
                    change.execute("REPLACE INTO subscription (artist_id, at) VALUES (?1, ?2)", params![id, now()])?;
                } else {
                    change.execute("DELETE FROM subscription WHERE artist_id = ?1", [id])?;
                }
            }
            Ok(!artist_ids.is_empty())
        })
    }

    // All lists: the most recent first

    pub fn liked(&self) -> Vec<String> {
        self.read(|profile| column(profile, "SELECT video_id FROM rating WHERE liked ORDER BY at DESC, rowid DESC", []))
    }
    pub fn saved(&self) -> Vec<String> {
        self.read(|profile| column(profile, "SELECT playlist_id FROM saved ORDER BY at DESC, rowid DESC", []))
    }
    pub fn subscribed(&self) -> Vec<String> {
        self.read(|profile| column(profile, "SELECT artist_id FROM subscription ORDER BY at DESC, rowid DESC", []))
    }

    /// The new playlist's id, or `None` without a title.
    pub fn create_playlist(&self, title: &str, description: &str, video_ids: &[&str]) -> Option<String> {
        let title = trim(title);
        if title.is_empty() {
            return None;
        }
        let id = format!("PLown{}{}", base36(now().unsigned_abs()), base36(rand::random::<u32>().into()));
        let created = self.change(|change| {
            let sql = "INSERT INTO own_playlist (id, title, description, at) VALUES (?1, ?2, ?3, ?4)";
            change.execute(sql, params![id, title, trim(description), now()])?;
            for video_id in video_ids {
                append(change, &id, video_id)?;
            }
            Ok(true)
        });
        created.then_some(id)
    }
    pub fn delete_playlist(&self, id: &str) -> bool {
        self.change(|change| Ok(change.execute("DELETE FROM own_playlist WHERE id = ?1", [id])? > 0))
    }
    pub fn edit_playlist(&self, id: &str, actions: &[PlaylistAction]) -> bool {
        if !self.marks().is_own(id) {
            return false;
        }
        self.change(|change| {
            for action in actions {
                match *action {
                    PlaylistAction::AddVideo(video_id) => append(change, id, video_id)?,
                    PlaylistAction::RemoveVideo(video_id) => {
                        change.execute("DELETE FROM own_playlist_song WHERE playlist_id = ?1 AND video_id = ?2", [id, video_id])?;
                    }
                    PlaylistAction::SetName(name) if trim(name).is_empty() => {}
                    PlaylistAction::SetName(name) => {
                        change.execute("UPDATE own_playlist SET title = ?2 WHERE id = ?1", [id, trim(name)])?;
                    }
                    PlaylistAction::SetDescription(description) => {
                        change.execute("UPDATE own_playlist SET description = ?2 WHERE id = ?1", [id, trim(description)])?;
                    }
                }
            }
            Ok(true)
        })
    }

    pub fn own_playlists(&self) -> Vec<Playlist> {
        self.read(|profile| {
            let mut query = profile.prepare_cached(&format!("{OWN} ORDER BY at DESC, rowid DESC"))?;
            query.query_map([], own_playlist)?.collect()
        })
    }
    pub fn own_playlist(&self, id: &str) -> Option<Playlist> {
        self.read(|profile| profile.query_row(&format!("{OWN} WHERE id = ?1"), [id], own_playlist).optional())
    }
    /// The songs of one, in its order.
    pub fn own_playlist_songs(&self, id: &str) -> Vec<String> {
        self.read(|profile| column(profile, "SELECT video_id FROM own_playlist_song WHERE playlist_id = ?1 ORDER BY position", [id]))
    }

    pub fn played(&self, video_id: &str) {
        self.change(|change| {
            change.execute("INSERT INTO play (video_id, at) VALUES (?1, ?2)", params![video_id, now()])?;
            change.execute("DELETE FROM play WHERE id <= (SELECT max(id) FROM play) - ?1", [MAX_PLAYS])?;
            Ok(true)
        });
    }
    /// Songs that were played, each once.
    pub fn plays(&self, count: usize) -> Vec<String> {
        let sql = "SELECT video_id FROM play GROUP BY video_id ORDER BY max(id) DESC LIMIT ?1";
        self.read(|profile| column(profile, sql, [count]))
    }
}

const OWN: &str = "SELECT id, title, description, (SELECT count(*) FROM own_playlist_song WHERE playlist_id = id) FROM own_playlist";

fn own_playlist(row: &Row) -> rusqlite::Result<Playlist> {
    let id: String = row.get(0)?;
    Ok(Playlist {
        kind: PlaylistKind::Own,
        title: row.get(1)?,
        description: row.get(2)?,
        owner: "You".into(),
        count: row.get(3)?,
        cover: drawn(&id),
        id,
        shared: false,
    })
}

/// A song is in a playlist only once.
fn append(change: &Transaction, playlist_id: &str, video_id: &str) -> rusqlite::Result<()> {
    let next = "SELECT coalesce(max(position), 0) + 1 FROM own_playlist_song WHERE playlist_id = ?1";
    let sql = format!("INSERT OR IGNORE INTO own_playlist_song (playlist_id, position, video_id) VALUES (?1, ({next}), ?2)");
    change.execute(&sql, [playlist_id, video_id]).map(drop)
}

#[cfg(test)]
mod tests {
    use super::{
        super::tests::{reopen, store},
        *,
    };

    #[test]
    fn the_library_is_there_again_most_recent_first() {
        let (home, store) = store();
        for id in ["a", "b", "c"] {
            assert!(store.rate(id, LikeStatus::Like) && store.save(id, true) && store.subscribe(&[id], true));
        }
        store.rate("b", LikeStatus::Dislike);
        store.rate("a", LikeStatus::Like);
        store.save("c", false);
        store.subscribe(&["a", "b"], false);
        drop(store);
        let store = reopen(&home);
        assert_eq!(store.liked(), ["a", "c"]);
        assert_eq!(store.saved(), ["b", "a"]);
        assert_eq!(store.subscribed(), ["c"]);
        let marks = store.marks();
        assert_eq!(["a", "b", "x"].map(|id| marks.like_status(id)), [LikeStatus::Like, LikeStatus::Dislike, LikeStatus::Indifferent]);
        assert!(marks.is_saved("b") && marks.is_subscribed("c") && !marks.is_subscribed("a"));
    }

    #[test]
    fn a_playlist_is_filled_edited_and_deleted() {
        let (_home, store) = store();
        assert_eq!(store.create_playlist(" ", "", &[]), None);
        let id = store.create_playlist(" Mine ", "", &["a", "b", "a"]).unwrap();
        let edits = [
            PlaylistAction::RemoveVideo("a"),
            PlaylistAction::AddVideo("c"),
            PlaylistAction::AddVideo("b"),
            PlaylistAction::AddVideo("a"),
            PlaylistAction::SetName(""),
            PlaylistAction::SetDescription("About"),
        ];
        assert!(store.edit_playlist(&id, &edits));
        assert_eq!(store.own_playlist_songs(&id), ["b", "c", "a"]);
        let own = store.own_playlist(&id).unwrap();
        assert_eq!((own.title.as_str(), own.description.as_str(), own.count), ("Mine", "About", Some(3)));
        assert!(!store.edit_playlist("PLother", &edits));
        assert!(store.delete_playlist(&id) && !store.delete_playlist(&id));
        assert!(store.own_playlist_songs(&id).is_empty() && !store.marks().is_own(&id));
    }

    #[test]
    fn plays_list_each_song_once() {
        let (_home, store) = store();
        for id in ["a", "b", "a", "c"] {
            store.played(id);
        }
        assert_eq!(store.plays(2), ["c", "a"]);
    }
}
