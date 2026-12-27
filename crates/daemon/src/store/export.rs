//! A library as a file that can be read without Avocado.
use avocado_library::LIKED_ID;
use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::{Facts, Store, facts};

/// Times are in milliseconds since 1970.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Export {
    pub likes: Vec<Marked>,
    pub dislikes: Vec<Marked>,
    /// Playlists and albums of others.
    pub saved: Vec<Marked>,
    pub subscriptions: Vec<Marked>,
    pub playlists: Vec<Own>,
    pub plays: Vec<Marked>,
    /// About all of these, as far as it is known. Without them, only ids would be left if the server forgot something.
    pub known: Facts,
}
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marked {
    pub id: String,
    #[serde(default)]
    pub at: i64,
}
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Own {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub at: i64,
    /// In their order.
    pub songs: Vec<String>,
}

/// As the server makes them. Anything else could end up in a request that means something else.
fn is_id(id: &str) -> bool {
    (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

impl Store {
    pub fn export(&self) -> rusqlite::Result<Export> {
        // Copies what only the cache knows
        let songs = self.own_playlists().into_iter().flat_map(|list| self.own_playlist_songs(&list.id));
        for id in self.liked().into_iter().chain(songs) {
            self.song(&id, true);
        }
        self.saved().iter().for_each(|id| drop((self.album(id), self.playlist(id))));
        self.subscribed().iter().for_each(|id| drop(self.artist(id)));

        let playlists = self.own_playlists().into_iter().rev();
        let songs: Vec<_> = playlists.map(|list| (self.own_playlist_songs(&list.id), list)).collect();
        let profile = self.profile();
        let marked = |sql: &str| {
            let mut query = profile.prepare(sql)?;
            query.query_map([], |row| Ok(Marked { id: row.get(0)?, at: row.get(1)? }))?.collect::<rusqlite::Result<Vec<_>>>()
        };
        let created = |id: &str| profile.query_row("SELECT at FROM own_playlist WHERE id = ?1", [id], |row| row.get(0));
        Ok(Export {
            likes: marked("SELECT video_id, at FROM rating WHERE liked ORDER BY at, rowid")?,
            dislikes: marked("SELECT video_id, at FROM rating WHERE NOT liked ORDER BY at, rowid")?,
            saved: marked("SELECT playlist_id, at FROM saved ORDER BY at, rowid")?,
            subscriptions: marked("SELECT artist_id, at FROM subscription ORDER BY at, rowid")?,
            playlists: songs
                .into_iter()
                .map(|(songs, list)| {
                    Ok(Own { at: created(&list.id)?, id: list.id, title: list.title, description: list.description, songs })
                })
                .collect::<rusqlite::Result<_>>()?,
            plays: marked("SELECT video_id, at FROM play ORDER BY id")?,
            known: facts::all(&profile)?,
        })
    }

    /// Into an empty library. What isn't an id is left out.
    pub fn import(&self, export: &Export) -> rusqlite::Result<()> {
        facts::write(&mut self.profile(), &export.known)?;
        {
            let mut profile = self.profile();
            let change = profile.transaction()?;
            let add = |sql: &str, rows: &[Marked]| {
                let mut insert = change.prepare(sql)?;
                rows.iter().filter(|row| is_id(&row.id)).try_for_each(|row| insert.execute(params![row.id, row.at]).map(drop))
            };
            add("REPLACE INTO rating (video_id, liked, at) VALUES (?1, TRUE, ?2)", &export.likes)?;
            add("REPLACE INTO rating (video_id, liked, at) VALUES (?1, FALSE, ?2)", &export.dislikes)?;
            add("REPLACE INTO saved (playlist_id, at) VALUES (?1, ?2)", &export.saved)?;
            add("REPLACE INTO subscription (artist_id, at) VALUES (?1, ?2)", &export.subscriptions)?;
            add("INSERT INTO play (video_id, at) VALUES (?1, ?2)", &export.plays)?;
            for list in export.playlists.iter().filter(|list| is_id(&list.id) && list.id != LIKED_ID && !list.title.trim().is_empty()) {
                let sql = "REPLACE INTO own_playlist (id, title, description, at) VALUES (?1, ?2, ?3, ?4)";
                change.execute(sql, params![list.id, list.title.trim(), list.description, list.at])?;
                let sql = "INSERT OR IGNORE INTO own_playlist_song (playlist_id, position, video_id) VALUES (?1, ?2, ?3)";
                for (position, song) in list.songs.iter().filter(|id| is_id(id)).enumerate() {
                    change.execute(sql, params![list.id, position + 1, song])?;
                }
            }
            change.commit()?;
        }
        self.read_marks()
    }
}

#[cfg(test)]
mod tests {
    use avocado_library::{LikeStatus, Song};

    use super::{super::tests::store, *};

    #[test]
    fn a_library_can_be_taken_along() {
        let (_home, from) = store();
        let song = |id: &str| Song { video_id: id.into(), title: format!("Song {id}"), ..Song::default() };
        from.learn(&Facts { songs: ["a", "b", "c"].map(song).to_vec(), ..Facts::default() });
        from.rate("a", LikeStatus::Like);
        from.rate("b", LikeStatus::Like);
        from.rate("c", LikeStatus::Dislike);
        from.save("PLx", true);
        from.subscribe(&["UCx"], true);
        from.create_playlist("First", "About", &["b", "a"]).unwrap();
        from.create_playlist("Second", "", &[]).unwrap();
        from.played("a");
        let export = from.export().unwrap();

        let (_home, to) = store();
        let json = serde_json::to_string(&export).unwrap();
        to.import(&serde_json::from_str(&json).unwrap()).unwrap();
        assert_eq!(to.liked(), ["b", "a"]);
        assert_eq!(to.own_playlists(), from.own_playlists());
        assert_eq!(to.own_playlist_songs(&export.playlists[0].id), ["b", "a"]);
        assert_eq!(to.song("b", true).unwrap().title, "Song b");
        assert_eq!((to.marks(), to.plays(9)), (from.marks(), from.plays(9)));
        assert_eq!(to.export().unwrap(), export);
    }

    #[test]
    fn a_hand_made_or_odd_file_is_taken_as_far_as_it_makes_sense() {
        let (_home, store) = store();
        let json = r#"{ "likes": [{ "id": "a" }, { "id": "../b" }, { "id": "" }],
            "playlists": [{ "id": "PLx", "title": "x", "songs": ["a", "a", "b c"] }, { "id": "LM", "title": "y", "songs": [] }] }"#;
        store.import(&serde_json::from_str(json).unwrap()).unwrap();
        assert_eq!(store.liked(), ["a"]);
        assert_eq!(store.own_playlists().len(), 1);
        assert_eq!(store.own_playlist_songs("PLx"), ["a"]);
    }
}
