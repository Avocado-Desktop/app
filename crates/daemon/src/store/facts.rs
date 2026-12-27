//! Songs, albums, artists and playlists, as far as the server told about them.
use avocado_library::{Album, Artist, Link, Playlist, Song};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Store;

/// Found in the answers of a server. What a page leaves out stays as it was known before.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Facts {
    pub songs: Vec<Song>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
    pub playlists: Vec<Playlist>,
}

fn json(value: &Value) -> Option<String> {
    (!value.is_null()).then(|| value.to_string())
}
fn cover(row: &Row, column: usize) -> rusqlite::Result<Value> {
    let text: Option<String> = row.get(column)?;
    Ok(text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default())
}
fn artists(row: &Row, column: usize) -> rusqlite::Result<Vec<Link>> {
    let text: String = row.get(column)?;
    serde_json::from_str(&text).map_err(|error| rusqlite::Error::FromSqlConversionFailure(column, Type::Text, error.into()))
}
fn names(links: &[Link]) -> String {
    serde_json::to_string(links).unwrap_or_else(|_| "[]".into())
}

pub(super) fn write(connection: &mut Connection, facts: &Facts) -> rusqlite::Result<()> {
    // Names that lead somewhere are worth more than bare ones
    const ARTISTS: &str = "CASE WHEN excluded.artists LIKE '%\"id\"%' OR artists = '[]' THEN excluded.artists ELSE artists END";
    let change = connection.transaction()?;
    {
        let mut song = change.prepare_cached(&format!(
            "INSERT INTO song (video_id, title, seconds, artists, album, album_id, year, cover, explicit)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
            ON CONFLICT DO UPDATE SET title = excluded.title, seconds = coalesce(excluded.seconds, seconds), artists = {ARTISTS},
                album = coalesce(excluded.album, album), album_id = coalesce(excluded.album_id, album_id),
                year = coalesce(excluded.year, year), cover = coalesce(excluded.cover, cover), explicit = max(explicit, excluded.explicit)"
        ))?;
        for s in &facts.songs {
            let (album, album_id) = s.album.as_ref().map_or((None, None), |album| (Some(&album.name), album.id.as_ref()));
            song.execute(params![s.video_id, s.title, s.seconds, names(&s.artists), album, album_id, s.year, json(&s.cover), s.explicit])?;
        }
        let mut album = change.prepare_cached(&format!(
            "INSERT INTO album (playlist_id, id, title, year, artists, cover) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT DO UPDATE SET id = excluded.id, title = excluded.title, year = coalesce(excluded.year, year),
                artists = {ARTISTS}, cover = coalesce(excluded.cover, cover)"
        ))?;
        for a in &facts.albums {
            album.execute(params![a.playlist_id, a.id, a.title, a.year, names(&a.artists), json(&a.cover)])?;
        }
        let mut artist = change.prepare_cached(
            "INSERT INTO artist (id, name, audience, cover) VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT DO UPDATE SET name = excluded.name, audience = coalesce(excluded.audience, audience),
                cover = coalesce(excluded.cover, cover)",
        )?;
        for a in &facts.artists {
            artist.execute(params![a.id, a.name, a.audience, json(&a.cover)])?;
        }
        let mut playlist = change.prepare_cached(
            "INSERT INTO playlist (id, title, description, owner, count, cover) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT DO UPDATE SET title = excluded.title, cover = coalesce(excluded.cover, cover), count = coalesce(excluded.count, count),
                description = iif(excluded.description = '', description, excluded.description),
                owner = iif(excluded.owner = '', owner, excluded.owner)",
        )?;
        for p in &facts.playlists {
            playlist.execute(params![p.id, p.title, p.description, p.owner, p.count, json(&p.cover)])?;
        }
    }
    change.commit()
}

fn song(connection: &Connection, video_id: &str) -> rusqlite::Result<Option<Song>> {
    connection.prepare_cached("SELECT * FROM song WHERE video_id = ?1")?.query_row([video_id], read_song).optional()
}
fn read_song(row: &Row) -> rusqlite::Result<Song> {
    let (album, id): (Option<String>, Option<String>) = (row.get(4)?, row.get(5)?);
    Ok(Song {
        video_id: row.get(0)?,
        title: row.get(1)?,
        seconds: row.get(2)?,
        artists: artists(row, 3)?,
        album: album.map(|name| Link { name, id }),
        year: row.get(6)?,
        cover: cover(row, 7)?,
        explicit: row.get(8)?,
    })
}
fn album(connection: &Connection, playlist_id: &str) -> rusqlite::Result<Option<Album>> {
    connection.prepare_cached("SELECT * FROM album WHERE playlist_id = ?1")?.query_row([playlist_id], read_album).optional()
}
fn read_album(row: &Row) -> rusqlite::Result<Album> {
    Ok(Album {
        playlist_id: row.get(0)?,
        id: row.get(1)?,
        title: row.get(2)?,
        year: row.get(3)?,
        artists: artists(row, 4)?,
        cover: cover(row, 5)?,
    })
}
fn artist(connection: &Connection, id: &str) -> rusqlite::Result<Option<Artist>> {
    connection.prepare_cached("SELECT * FROM artist WHERE id = ?1")?.query_row([id], read_artist).optional()
}
fn read_artist(row: &Row) -> rusqlite::Result<Artist> {
    Ok(Artist { id: row.get(0)?, name: row.get(1)?, audience: row.get(2)?, cover: cover(row, 3)? })
}
fn playlist(connection: &Connection, id: &str) -> rusqlite::Result<Option<Playlist>> {
    connection.prepare_cached("SELECT * FROM playlist WHERE id = ?1")?.query_row([id], read_playlist).optional()
}
fn read_playlist(row: &Row) -> rusqlite::Result<Playlist> {
    Ok(Playlist {
        id: row.get(0)?,
        title: row.get(1)?,
        description: row.get(2)?,
        owner: row.get(3)?,
        count: row.get(4)?,
        cover: cover(row, 5)?,
        shared: true,
        ..Playlist::default()
    })
}

/// Everything there is.
pub(super) fn all(connection: &Connection) -> rusqlite::Result<Facts> {
    fn rows<T>(connection: &Connection, table: &str, read: fn(&Row) -> rusqlite::Result<T>) -> rusqlite::Result<Vec<T>> {
        connection.prepare(&format!("SELECT * FROM {table} ORDER BY 1"))?.query_map([], read)?.collect()
    }
    Ok(Facts {
        songs: rows(connection, "song", read_song)?,
        albums: rows(connection, "album", read_album)?,
        artists: rows(connection, "artist", read_artist)?,
        playlists: rows(connection, "playlist", read_playlist)?,
    })
}

/// Whether nothing is missing that a page would show.
fn is_whole(song: &Song) -> bool {
    song.seconds.is_some() && !song.artists.is_empty() && !song.cover.is_null()
}

impl Store {
    pub fn learn(&self, facts: &Facts) {
        if let Err(error) = write(&mut self.cache(), facts) {
            tracing::warn!("Songs could not be cached: {error}");
        }
    }

    /// First what the profile has, then what the cache has. The latter is copied over, since the cache may go.
    fn recall<T>(
        &self,
        id: &str,
        read: impl Fn(&Connection, &str) -> rusqlite::Result<Option<T>>,
        enough: impl Fn(&T) -> bool,
        facts: impl Fn(T) -> Facts,
    ) -> Option<T> {
        let known = |connection: &Connection| read(connection, id).inspect_err(|error| tracing::warn!("{id}: {error}")).ok().flatten();
        let own = known(&self.profile());
        if own.as_ref().is_some_and(&enough) {
            return own;
        }
        let Some(cached) = known(&self.cache()) else { return own };
        if let Err(error) = write(&mut self.profile(), &facts(cached)) {
            tracing::warn!("{id}: {error}");
        }
        known(&self.profile())
    }
    /// Only if it is fully known, unless `anything` will do.
    pub fn song(&self, video_id: &str, anything: bool) -> Option<Song> {
        let song = self.recall(video_id, song, is_whole, |song| Facts { songs: vec![song], ..Facts::default() })?;
        (anything || is_whole(&song)).then_some(song)
    }
    pub fn album(&self, playlist_id: &str) -> Option<Album> {
        self.recall(playlist_id, album, |album| !album.cover.is_null(), |album| Facts { albums: vec![album], ..Facts::default() })
    }
    pub fn artist(&self, id: &str) -> Option<Artist> {
        self.recall(id, artist, |artist| !artist.cover.is_null(), |artist| Facts { artists: vec![artist], ..Facts::default() })
    }
    pub fn playlist(&self, id: &str) -> Option<Playlist> {
        self.recall(id, playlist, |playlist| !playlist.cover.is_null(), |list| Facts { playlists: vec![list], ..Facts::default() })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        super::tests::{reopen, store},
        *,
    };

    #[test]
    fn a_page_with_less_takes_nothing_away() {
        let (_home, store) = store();
        let whole = Song {
            video_id: "a".into(),
            title: "Song".into(),
            seconds: Some(200),
            artists: vec![Link::new("Someone", "UC1")],
            album: Some(Link::new("Album", "MPREb_1")),
            year: Some("2024".into()),
            cover: json!({ "thumbnails": [] }),
            explicit: true,
        };
        store.learn(&Facts { songs: vec![whole.clone()], ..Facts::default() });
        let bare = Song {
            video_id: "a".into(),
            title: "Song".into(),
            artists: vec![Link { name: "Someone else".into(), id: None }],
            ..Song::default()
        };
        store.learn(&Facts { songs: vec![bare], ..Facts::default() });
        assert_eq!(store.song("a", false), Some(whole));
    }

    #[test]
    fn what_a_profile_uses_survives_without_the_cache() {
        let (home, store) = store();
        let song = Song { video_id: "a".into(), title: "Song".into(), ..Song::default() };
        store.learn(&Facts { songs: vec![song.clone(), Song { video_id: "b".into(), ..song.clone() }], ..Facts::default() });
        assert_eq!(store.song("a", false), None, "it isn't whole");
        assert_eq!(store.song("a", true), Some(song.clone()));
        drop(store);
        std::fs::remove_dir_all(home.path().join("servers")).unwrap();
        let store = reopen(&home);
        assert_eq!(store.song("a", true), Some(song));
        assert_eq!(store.song("b", true), None);
    }
}
