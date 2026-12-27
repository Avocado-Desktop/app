//! What the server says, and what that is in our words. Ids get the beginnings that pages know them by.
use avocado_library::{Album, Artist, Link, Playlist, PlaylistKind, Song, drawn, strings::encode_uri_component};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

const ALBUM: &str = "MPREb_";
const ALBUM_LIST: &str = "OLAK5uy_";
const ARTIST: &str = "UC";
const PLAYLIST: &str = "PL";

pub fn album_page(id: &str) -> String {
    format!("{ALBUM}{id}")
}
pub fn album_list(id: &str) -> String {
    format!("{ALBUM_LIST}{id}")
}
pub fn artist_page(id: &str) -> String {
    format!("{ARTIST}{id}")
}
pub fn playlist_list(id: &str) -> String {
    format!("{PLAYLIST}{id}")
}
pub fn album_of_page(id: &str) -> Option<&str> {
    id.strip_prefix(ALBUM)
}
pub fn album_of_list(id: &str) -> Option<&str> {
    id.strip_prefix(ALBUM_LIST)
}
pub fn artist_of(id: &str) -> Option<&str> {
    id.strip_prefix(ARTIST)
}
pub fn playlist_of(id: &str) -> Option<&str> {
    id.strip_prefix(PLAYLIST)
}

/// Some servers count instead of naming.
fn id<'de, D: Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    Ok(maybe_id(from)?.unwrap_or_default())
}
fn maybe_id<'de, D: Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(from)? {
        Value::String(id) if !id.is_empty() => Some(id),
        Value::Number(id) => Some(id.to_string()),
        _ => None,
    })
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Child {
    #[serde(deserialize_with = "id")]
    pub id: String,
    pub title: String,
    pub album: Option<String>,
    pub artist: Option<String>,
    #[serde(deserialize_with = "maybe_id")]
    pub album_id: Option<String>,
    #[serde(deserialize_with = "maybe_id")]
    pub artist_id: Option<String>,
    #[serde(deserialize_with = "maybe_id")]
    pub cover_art: Option<String>,
    pub artists: Vec<Named>,
    pub duration: Option<f64>,
    pub year: Option<i64>,
    pub genre: Option<String>,
    pub suffix: Option<String>,
    pub content_type: Option<String>,
    pub bit_rate: Option<u64>,
    pub play_count: Option<u64>,
    pub user_rating: Option<u8>,
    pub starred: Option<String>,
    pub is_video: bool,
    pub explicit_status: Option<String>,
    pub replay_gain: Option<ReplayGain>,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ReplayGain {
    track_gain: Option<f64>,
    fallback_gain: Option<f64>,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Named {
    #[serde(deserialize_with = "id")]
    pub id: String,
    pub name: String,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AlbumId3 {
    #[serde(deserialize_with = "id")]
    pub id: String,
    pub name: String,
    pub artist: Option<String>,
    #[serde(deserialize_with = "maybe_id")]
    pub artist_id: Option<String>,
    pub artists: Vec<Named>,
    #[serde(deserialize_with = "maybe_id")]
    pub cover_art: Option<String>,
    pub year: Option<i64>,
    pub song_count: usize,
    pub starred: Option<String>,
    pub song: Vec<Child>,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ArtistId3 {
    #[serde(deserialize_with = "id")]
    pub id: String,
    pub name: String,
    #[serde(deserialize_with = "maybe_id")]
    pub cover_art: Option<String>,
    pub album_count: Option<usize>,
    pub starred: Option<String>,
    pub album: Vec<AlbumId3>,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ArtistInfo {
    pub biography: Option<String>,
    pub similar_artist: Vec<ArtistId3>,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct List {
    #[serde(deserialize_with = "id")]
    pub id: String,
    pub name: String,
    pub comment: Option<String>,
    pub owner: Option<String>,
    pub song_count: usize,
    pub created: Option<String>,
    #[serde(deserialize_with = "maybe_id")]
    pub cover_art: Option<String>,
    pub readonly: bool,
    pub entry: Vec<Child>,
}
/// Any answer that lists some of these.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Found {
    pub artist: Vec<ArtistId3>,
    pub album: Vec<AlbumId3>,
    pub song: Vec<Child>,
    pub playlist: Vec<List>,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Artists {
    pub index: Vec<Found>,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Genre {
    pub value: String,
    pub album_count: usize,
    pub song_count: usize,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Genres {
    pub genre: Vec<Genre>,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LyricsList {
    pub structured_lyrics: Vec<Lyrics>,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Lyrics {
    pub synced: bool,
    pub kind: Option<String>,
    /// Milliseconds by which it all comes sooner.
    pub offset: f64,
    pub line: Vec<LyricLine>,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct LyricLine {
    pub start: Option<f64>,
    pub end: Option<f64>,
    pub value: String,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct PlainLyrics {
    pub value: Option<String>,
}

fn links(artists: &[Named], name: Option<&String>, id: Option<&String>) -> Vec<Link> {
    if artists.is_empty() {
        let id = id.map(|id| artist_page(id));
        return name.filter(|name| !name.is_empty()).map(|name| Link { name: name.clone(), id }).into_iter().collect();
    }
    let page = |id: &String| (!id.is_empty()).then(|| artist_page(id));
    artists.iter().map(|artist| Link { name: artist.name.clone(), id: page(&artist.id) }).collect()
}
fn year(year: Option<i64>) -> Option<String> {
    year.filter(|year| (1000..=9999).contains(year)).map(|year| year.to_string())
}

/// Makes addresses of covers. `0`: the id of the [server](super::Subsonic).
pub struct Covers<'a>(pub &'a str);
impl Covers<'_> {
    /// Asked for with the login by the background process, so there is none in the address. Without one, something is drawn.
    fn of(&self, cover: Option<&String>, id: &str) -> Value {
        let Some(cover) = cover else { return drawn(id) };
        let sizes = [120, 300, 600].map(|size| {
            let url = format!("/cover/{}/{}?size={size}", self.0, encode_uri_component(cover));
            json!({ "url": url, "width": size, "height": size })
        });
        json!({ "thumbnails": sizes })
    }
    pub fn song(&self, song: &Child) -> Song {
        let album = song.album.as_ref().filter(|name| !name.is_empty());
        Song {
            video_id: song.id.clone(),
            title: if song.title.trim().is_empty() { "Untitled".into() } else { song.title.clone() },
            seconds: song.duration.filter(|seconds| *seconds > 0.).map(|seconds| seconds.round() as u32),
            artists: links(&song.artists, song.artist.as_ref(), song.artist_id.as_ref()),
            album: album.map(|name| Link { name: name.clone(), id: song.album_id.as_ref().map(|id| album_page(id)) }),
            year: year(song.year),
            cover: self.of(song.cover_art.as_ref(), song.album_id.as_ref().unwrap_or(&song.id)),
            explicit: song.explicit_status.as_deref() == Some("explicit"),
        }
    }
    /// Without videos, which can't be shown.
    pub fn songs(&self, songs: &[Child]) -> Vec<Song> {
        songs.iter().filter(|song| !song.is_video && !song.id.is_empty()).map(|song| self.song(song)).collect()
    }
    pub fn album(&self, album: &AlbumId3) -> Album {
        Album {
            id: album_page(&album.id),
            playlist_id: album_list(&album.id),
            title: if album.name.trim().is_empty() { "Untitled".into() } else { album.name.clone() },
            year: year(album.year),
            artists: links(&album.artists, album.artist.as_ref(), album.artist_id.as_ref()),
            cover: self.of(album.cover_art.as_ref(), &album.id),
        }
    }
    pub fn albums(&self, albums: &[AlbumId3]) -> Vec<Album> {
        albums.iter().filter(|album| !album.id.is_empty()).map(|album| self.album(album)).collect()
    }
    pub fn artist(&self, artist: &ArtistId3) -> Artist {
        let count = artist.album_count.filter(|count| *count > 0);
        Artist {
            id: artist_page(&artist.id),
            name: artist.name.clone(),
            audience: count.map(|count| format!("{count} album{}", if count == 1 { "" } else { "s" })),
            cover: self.of(artist.cover_art.as_ref(), &artist.id),
        }
    }
    /// Similar ones may not be on the server, which shows by their lack of an id.
    pub fn artists(&self, artists: &[ArtistId3]) -> Vec<Artist> {
        artists.iter().filter(|artist| !artist.id.is_empty() && artist.id != "-1").map(|artist| self.artist(artist)).collect()
    }
    pub fn playlist(&self, list: &List, own: bool) -> Playlist {
        Playlist {
            id: playlist_list(&list.id),
            kind: if own { PlaylistKind::Own } else { PlaylistKind::Other },
            title: if list.name.trim().is_empty() { "Untitled".into() } else { list.name.clone() },
            description: list.comment.clone().unwrap_or_default(),
            owner: if own { "You".into() } else { list.owner.clone().unwrap_or_default() },
            count: Some(list.song_count),
            cover: self.of(list.cover_art.as_ref(), &list.id),
            shared: false,
        }
    }
}

impl Child {
    /// In dB, how much louder it is than what YouTube aims for, which is what the player evens out to: that is -14 LUFS, and a replay
    /// gain leads to -18.
    pub fn loudness_db(&self) -> Option<f64> {
        let gain = self.replay_gain.as_ref()?;
        let gain = gain.track_gain.or(gain.fallback_gain).filter(|gain| gain.is_finite() && *gain != 0.)?;
        Some(-4. - gain)
    }
    /// Files that can be played as they are. Of the others, the server is asked for an MP3.
    pub fn is_playable(&self) -> bool {
        const KNOWN: [&str; 14] = ["mp3", "flac", "ogg", "oga", "opus", "m4a", "m4b", "mp4", "aac", "alac", "wav", "webm", "mka", "mkv"];
        let suffix = self.suffix.as_deref().unwrap_or_default().to_lowercase();
        KNOWN.contains(&suffix.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_are_read_from_old_and_new_servers() {
        let old = json!({ "id": 7, "title": "One", "artist": "Somebody", "artistId": 3, "album": "First", "albumId": 4, "duration": 61, "year": 0 });
        let song = Covers("s").song(&serde_json::from_value(old).unwrap());
        assert_eq!((song.video_id.as_str(), song.seconds, song.year.as_ref()), ("7", Some(61), None));
        assert_eq!(song.artists, [Link::new("Somebody", "UC3")]);
        assert_eq!(song.album, Some(Link::new("First", "MPREb_4")));
        let new = json!({
            "id": "a/b", "title": "Two", "artist": "A & B", "artistId": "a", "coverArt": "c d", "explicitStatus": "explicit",
            "artists": [{ "id": "a", "name": "A" }, { "id": "b", "name": "B" }], "replayGain": { "trackGain": -8.0, "albumGain": -7.0 },
        });
        let new: Child = serde_json::from_value(new).unwrap();
        assert_eq!(new.loudness_db(), Some(4.));
        let song = Covers("s").song(&new);
        assert!(song.explicit && song.artists.len() == 2);
        assert_eq!(song.cover["thumbnails"][0]["url"], "/cover/s/c%20d?size=120");
    }
}
