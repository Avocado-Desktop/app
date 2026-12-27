//! The copy of a library that a server holds, and what that server is yet to be told.
use avocado_library::{Playlist, PlaylistKind};
use rusqlite::{OptionalExtension, Transaction, params};

use super::{Facts, Store, facts, library::column};
use crate::server::Starred;

/// So that a server that never comes back doesn't fill the disk.
const MAX_UNSENT: u32 = 5000;

/// What there is of everything, not only of what has a star.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Collected {
    Albums,
    Artists,
}
impl Collected {
    fn name(self) -> &'static str {
        match self {
            Self::Albums => "albums",
            Self::Artists => "artists",
        }
    }
}

fn fill(change: &Transaction, id: &str, songs: &[impl AsRef<str>]) -> rusqlite::Result<()> {
    change.execute("DELETE FROM own_playlist_song WHERE playlist_id = ?1", [id])?;
    let mut add = change.prepare("INSERT OR IGNORE INTO own_playlist_song (playlist_id, position, video_id) VALUES (?1, ?2, ?3)")?;
    songs.iter().enumerate().try_for_each(|(at, song)| add.execute(params![id, at + 1, song.as_ref()]).map(drop))
}

impl Store {
    /// Into the profile, unlike [`learn`](Self::learn), since a library is of no use without names.
    pub fn know(&self, facts: &Facts) {
        if let Err(error) = facts::write(&mut self.profile(), facts) {
            tracing::warn!("The library could not be copied: {error}");
        }
    }
    /// Dislikes stay: the server knows nothing of them.
    pub fn set_starred(&self, starred: &Starred) {
        self.know(&Facts {
            songs: starred.songs.iter().map(|(song, _)| song.clone()).collect(),
            albums: starred.albums.iter().map(|(album, _)| album.clone()).collect(),
            artists: starred.artists.iter().map(|(artist, _)| artist.clone()).collect(),
            playlists: vec![],
        });
        self.change(|change| {
            change.execute("DELETE FROM rating WHERE liked", [])?;
            for (song, at) in &starred.songs {
                change.execute("REPLACE INTO rating (video_id, liked, at) VALUES (?1, TRUE, ?2)", params![song.video_id, at])?;
            }
            change.execute("DELETE FROM saved WHERE playlist_id NOT LIKE 'PL%'", [])?;
            for (album, at) in &starred.albums {
                change.execute("REPLACE INTO saved (playlist_id, at) VALUES (?1, ?2)", params![album.playlist_id, at])?;
            }
            change.execute("DELETE FROM subscription", [])?;
            for (artist, at) in &starred.artists {
                change.execute("REPLACE INTO subscription (artist_id, at) VALUES (?1, ?2)", params![artist.id, at])?;
            }
            Ok(true)
        });
    }
    /// Those of others count as saved. The songs come later, one list at a time.
    pub fn set_playlists(&self, lists: &[(Playlist, i64)]) {
        self.know(&Facts { playlists: lists.iter().map(|(list, _)| list.clone()).collect(), ..Facts::default() });
        self.change(|change| {
            let known: Vec<String> = column(change, "SELECT id FROM own_playlist", [])?;
            let is_own = |id: &String| lists.iter().any(|(list, _)| list.id == *id && list.kind == PlaylistKind::Own);
            for gone in known.iter().filter(|id| !is_own(id)) {
                change.execute("DELETE FROM own_playlist WHERE id = ?1", [gone])?;
            }
            change.execute("DELETE FROM saved WHERE playlist_id LIKE 'PL%'", [])?;
            for (list, at) in lists {
                if list.kind == PlaylistKind::Own {
                    let sql = "INSERT INTO own_playlist (id, title, description, at) VALUES (?1, ?2, ?3, ?4)
                        ON CONFLICT DO UPDATE SET title = excluded.title, description = excluded.description, at = excluded.at";
                    change.execute(sql, params![list.id, list.title, list.description, at])?;
                } else {
                    change.execute("REPLACE INTO saved (playlist_id, at) VALUES (?1, ?2)", params![list.id, at])?;
                }
            }
            Ok(true)
        });
    }
    pub fn set_playlist_songs(&self, id: &str, songs: &[impl AsRef<str>]) {
        self.transact(|change| {
            // It may be gone meanwhile
            let there = change.query_row("SELECT 1 FROM own_playlist WHERE id = ?1", [id], |_| Ok(())).optional()?.is_some();
            if there {
                fill(change, id, songs)?;
            }
            Ok(there)
        });
    }
    /// One that the server has made.
    pub fn put_playlist(&self, id: &str, title: &str, description: &str, songs: &[&str]) {
        self.change(|change| {
            let sql = "REPLACE INTO own_playlist (id, title, description, at) VALUES (?1, ?2, ?3, ?4)";
            change.execute(sql, params![id, title, description, super::now()])?;
            fill(change, id, songs)?;
            Ok(true)
        });
    }

    /// A part of them, from a position on. `last`: there are none after it.
    pub fn collect(&self, kind: Collected, from: usize, ids: &[&str], last: bool) {
        self.transact(|change| {
            let until = if last { i64::MAX } else { i64::try_from(from + ids.len()).unwrap_or(i64::MAX) };
            let sql = "DELETE FROM collected WHERE kind = ?1 AND position >= ?2 AND position < ?3";
            change.execute(sql, params![kind.name(), from, until])?;
            let mut add = change.prepare("INSERT INTO collected (kind, position, id) VALUES (?1, ?2, ?3)")?;
            ids.iter().enumerate().try_for_each(|(at, id)| add.execute(params![kind.name(), from + at, id]).map(drop))?;
            Ok(true)
        });
    }
    pub fn collected(&self, kind: Collected, from: usize, count: usize) -> Vec<String> {
        let sql = "SELECT id FROM collected WHERE kind = ?1 ORDER BY position LIMIT ?3 OFFSET ?2";
        self.read(|profile| column(profile, sql, params![kind.name(), from, count]))
    }

    pub fn disliked(&self) -> Vec<String> {
        self.read(|profile| column(profile, "SELECT video_id FROM rating WHERE NOT liked ORDER BY at, rowid", []))
    }
    /// Found on the server. A like counts for more.
    pub fn dislike_too(&self, songs: &[&str]) {
        self.change(|change| {
            for song in songs {
                let sql = "INSERT OR IGNORE INTO rating (video_id, liked, at) VALUES (?1, FALSE, ?2)";
                change.execute(sql, params![song, super::now()])?;
            }
            Ok(true)
        });
    }

    pub fn owe_play(&self, video_id: &str, at: i64) {
        self.transact(|change| {
            change.execute("INSERT INTO unsent_play (video_id, at) VALUES (?1, ?2)", params![video_id, at])?;
            change.execute("DELETE FROM unsent_play WHERE id <= (SELECT max(id) FROM unsent_play) - ?1", [MAX_UNSENT])?;
            Ok(true)
        });
    }
    /// The oldest: its number, the song and when it began.
    pub fn owed_play(&self) -> Option<(i64, String, i64)> {
        self.read(|profile| {
            let sql = "SELECT id, video_id, at FROM unsent_play ORDER BY id LIMIT 1";
            profile.query_row(sql, [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).optional()
        })
    }
    pub fn settle_play(&self, number: i64) {
        self.transact(|change| Ok(change.execute("DELETE FROM unsent_play WHERE id = ?1", [number])? > 0));
    }
}

#[cfg(test)]
mod tests {
    use avocado_library::{Album, LikeStatus, Song};

    use super::{super::tests::store, *};

    #[test]
    fn a_copy_follows_the_server_and_keeps_what_it_does_not_know() {
        let (_home, store) = store();
        let song = |id: &str| Song { video_id: id.into(), title: id.into(), ..Song::default() };
        store.rate("bad", LikeStatus::Dislike);
        store.rate("old", LikeStatus::Like);
        let album = Album { playlist_id: "OLAK5uy_1".into(), id: "MPREb_1".into(), title: "One".into(), ..Album::default() };
        store.set_starred(&Starred { songs: vec![(song("a"), 1), (song("b"), 2)], albums: vec![(album, 1)], artists: vec![] });
        assert_eq!((store.liked(), store.disliked()), (vec!["b".into(), "a".into()], vec!["bad".into()]));
        let list = |id: &str, kind| Playlist { id: id.into(), title: id.into(), kind, ..Playlist::default() };
        store.set_playlists(&[(list("PL1", PlaylistKind::Own), 1), (list("PL2", PlaylistKind::Other), 2)]);
        store.set_playlist_songs("PL1", &["a", "b", "a"]);
        assert_eq!(store.own_playlist_songs("PL1"), ["a", "b"]);
        assert_eq!(store.saved(), ["PL2", "OLAK5uy_1"]);
        // Its songs outlast the next look at the lists, and go with it
        store.set_playlists(&[(list("PL1", PlaylistKind::Own), 1)]);
        assert_eq!((store.own_playlist_songs("PL1").len(), store.saved()), (2, vec!["OLAK5uy_1".into()]));
        store.set_playlists(&[]);
        store.set_playlist_songs("PL1", &["a"]);
        assert!(store.own_playlists().is_empty() && store.own_playlist_songs("PL1").is_empty());
        store.dislike_too(&["a", "c"]);
        assert_eq!(store.disliked(), ["bad", "c"]);
    }

    #[test]
    fn albums_are_collected_in_parts() {
        let (_home, store) = store();
        store.collect(Collected::Albums, 0, &["a", "b"], false);
        store.collect(Collected::Albums, 2, &["c", "d"], true);
        assert_eq!(store.collected(Collected::Albums, 1, 2), ["b", "c"]);
        store.collect(Collected::Albums, 0, &["x"], true);
        assert_eq!(store.collected(Collected::Albums, 0, 9), ["x"]);
        assert!(store.collected(Collected::Artists, 0, 9).is_empty());
    }

    #[test]
    fn plays_are_owed_in_their_order() {
        let (_home, store) = store();
        store.owe_play("a", 5);
        store.owe_play("b", 6);
        let (number, song, at) = store.owed_play().unwrap();
        assert_eq!((song.as_str(), at), ("a", 5));
        store.settle_play(number);
        assert_eq!(store.owed_play().unwrap().1, "b");
    }
}
