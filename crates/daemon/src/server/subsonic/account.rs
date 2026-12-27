//! The listener's own library on the server, which holds the truth about it.
use avocado_library::{Album, Artist, LikeStatus, Playlist, PlaylistAction, Song};

use super::{
    Subsonic,
    client::{Fault, Result},
    model::{Artists, Child, Found, List, album_of_list, artist_of, playlist_list, playlist_of},
};

/// Songs or albums that are asked for at once.
const PAGE: usize = 500;

/// What has a star, each with when it got it.
#[derive(Debug, Default)]
pub struct Starred {
    pub songs: Vec<(Song, i64)>,
    pub albums: Vec<(Album, i64)>,
    pub artists: Vec<(Artist, i64)>,
}
/// In milliseconds since 1970. What can't be read is older than everything else.
fn time(stamp: Option<&String>) -> i64 {
    stamp.and_then(|stamp| read_time(stamp)).unwrap_or_default()
}
/// "2026-01-02T03:04:05.678Z", also with less or an offset at its end, which doesn't matter for an order.
fn read_time(stamp: &str) -> Option<i64> {
    let number = |at: std::ops::Range<usize>| stamp.get(at)?.parse::<i64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13).unwrap_or(0), number(14..16).unwrap_or(0), number(17..19).unwrap_or(0));
    let millis = stamp.get(20..23).and_then(|part| part.parse::<i64>().ok()).unwrap_or(0);
    // Days since 1970, counting years from March, so that a leap day is their last
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + day - 1 - 719_468;
    Some((((days * 24 + hour) * 60 + minute) * 60 + second) * 1000 + millis)
}

impl Subsonic {
    pub async fn starred(&self) -> Result<Starred> {
        let Found { artist, album, song, .. } = self.client.get("getStarred2", "starred2", &[]).await?;
        let songs = song.iter().filter(|song| !song.is_video);
        Ok(Starred {
            songs: songs.map(|song| (self.model().song(song), time(song.starred.as_ref()))).collect(),
            albums: album.iter().map(|album| (self.model().album(album), time(album.starred.as_ref()))).collect(),
            artists: artist.iter().map(|artist| (self.model().artist(artist), time(artist.starred.as_ref()))).collect(),
        })
    }
    /// Each with whether it is the listener's own, and can be edited.
    pub(super) async fn lists(&self) -> Result<Vec<(List, bool)>> {
        let found: Found = self.client.get("getPlaylists", "playlists", &[]).await?;
        let user = self.login().user.to_lowercase();
        let own = |list: &List| !list.readonly && list.owner.as_ref().is_none_or(|owner| user.is_empty() || owner.to_lowercase() == user);
        Ok(found.playlist.into_iter().map(|list| (list.clone(), own(&list))).collect())
    }
    /// With when each was made.
    pub async fn playlists(&self) -> Result<Vec<(Playlist, i64)>> {
        let lists = self.lists().await?;
        Ok(lists.iter().map(|(list, own)| (self.model().playlist(list, *own), time(list.created.as_ref()))).collect())
    }
    pub async fn playlist_songs(&self, id: &str) -> Result<Vec<Song>> {
        Ok(self.model().songs(&self.list(playlist_of(id).unwrap_or(id)).await?.entry))
    }
    /// Everyone on the server.
    pub async fn artists(&self) -> Result<Vec<Artist>> {
        // They come in groups by their first letter
        let groups = self.client.get::<Artists>("getArtists", "artists", &[]).await?.index;
        Ok(groups.iter().flat_map(|group| self.model().artists(&group.artist)).collect())
    }
    /// A [`PAGE`] of all albums, by their artists.
    pub async fn all_albums(&self, from: usize) -> Result<Vec<Album>> {
        let (size, offset) = (PAGE.to_string(), from.to_string());
        let given = [("type", "alphabeticalByArtist"), ("size", size.as_str()), ("offset", &offset)];
        let found: Found = self.client.get("getAlbumList2", "albumList2", &given).await?;
        Ok(self.model().albums(&found.album))
    }
    /// A [`PAGE`] of all songs, and which of them have exactly one star. None after the last.
    pub async fn all_songs(&self, from: usize) -> Result<Option<Vec<(Song, bool)>>> {
        let (size, offset) = (PAGE.to_string(), from.to_string());
        // Without a query, everything matches
        let given = [("query", ""), ("artistCount", "0"), ("albumCount", "0"), ("songCount", size.as_str()), ("songOffset", &offset)];
        let found: Found = self.client.get("search3", "searchResult3", &given).await?;
        let one_star = |song: &Child| song.user_rating == Some(1);
        Ok((!found.song.is_empty()).then(|| found.song.iter().map(|song| (self.model().song(song), one_star(song))).collect()))
    }

    // Changes. Ids are those of pages

    pub async fn star(&self, song: &str, on: bool) -> Result<()> {
        self.client.tell(if on { "star" } else { "unstar" }, &[("id", song)]).await
    }
    /// 0 takes it away.
    pub async fn set_rating(&self, song: &str, stars: u8) -> Result<()> {
        self.client.tell("setRating", &[("id", song), ("rating", &stars.to_string())]).await
    }
    /// `one_star`: that is what a dislike is on the server. Otherwise the server isn't told about them.
    pub async fn rate(&self, song: &str, before: LikeStatus, after: LikeStatus, one_star: bool) -> Result<()> {
        use LikeStatus::{Dislike, Like};
        if (before == Like) != (after == Like) {
            self.star(song, after == Like).await?;
        }
        if one_star && (before == Dislike) != (after == Dislike) {
            self.set_rating(song, u8::from(after == Dislike)).await?;
        }
        Ok(())
    }
    pub async fn save(&self, list: &str, on: bool) -> Result<()> {
        let nothing = || Fault::Refused(0, "Only albums can be added to your library or taken out of it.".into());
        let album = album_of_list(list).ok_or_else(nothing)?;
        self.client.tell(if on { "star" } else { "unstar" }, &[("albumId", album)]).await
    }
    pub async fn subscribe(&self, artists: &[&str], on: bool) -> Result<()> {
        let ids: Vec<_> = artists.iter().filter_map(|id| artist_of(id)).map(|id| ("artistId", id)).collect();
        if ids.is_empty() { Ok(()) } else { self.client.tell(if on { "star" } else { "unstar" }, &ids).await }
    }

    /// Returns its id.
    pub async fn create_playlist(&self, name: &str, description: &str, songs: &[&str]) -> Result<String> {
        let mut given = vec![("name", name)];
        given.extend(songs.iter().map(|song| ("songId", *song)));
        let mut list: List = self.client.get("createPlaylist", "playlist", &given).await?;
        if list.id.is_empty() {
            // Old servers don't say
            let same = self.lists().await?.into_iter().map(|(list, _)| list).filter(|list| list.name == name);
            list = same.max_by_key(|list| time(list.created.as_ref())).ok_or(Fault::Strange)?;
        }
        if !description.is_empty() {
            self.client.tell("updatePlaylist", &[("playlistId", &list.id), ("comment", description)]).await?;
        }
        Ok(playlist_list(&list.id))
    }
    pub async fn delete_playlist(&self, id: &str) -> Result<()> {
        self.client.tell("deletePlaylist", &[("id", playlist_of(id).unwrap_or(id))]).await
    }
    pub async fn edit_playlist(&self, id: &str, actions: &[PlaylistAction<'_>]) -> Result<()> {
        let id = playlist_of(id).unwrap_or(id);
        let mut given: Vec<(&str, String)> = vec![];
        let changes_songs = |action: &PlaylistAction| matches!(action, PlaylistAction::AddVideo(_) | PlaylistAction::RemoveVideo(_));
        // Songs are taken out by their place, which only the server knows for sure
        let now = if actions.iter().any(changes_songs) { self.list(id).await?.entry } else { vec![] };
        for action in actions {
            match *action {
                PlaylistAction::AddVideo(song) if now.iter().any(|there| there.id == song) => {}
                PlaylistAction::AddVideo(song) => given.push(("songIdToAdd", song.into())),
                PlaylistAction::RemoveVideo(song) => {
                    let places = now.iter().enumerate().filter(|(_, there)| there.id == song);
                    given.extend(places.map(|(at, _)| ("songIndexToRemove", at.to_string())));
                }
                PlaylistAction::SetName(name) if name.trim().is_empty() => {}
                PlaylistAction::SetName(name) => given.push(("name", name.trim().into())),
                PlaylistAction::SetDescription(description) => given.push(("comment", description.trim().into())),
            }
        }
        if given.is_empty() {
            return Ok(());
        }
        given.insert(0, ("playlistId", id.into()));
        let given: Vec<_> = given.iter().map(|(name, value)| (*name, value.as_str())).collect();
        self.client.tell("updatePlaylist", &given).await
    }

    /// It is played right now.
    pub async fn now_playing(&self, song: &str) -> Result<()> {
        self.client.tell("scrobble", &[("id", song), ("submission", "false")]).await
    }
    /// It was played, beginning `at` that many milliseconds since 1970.
    pub async fn played(&self, song: &str, at: i64) -> Result<()> {
        self.client.tell("scrobble", &[("id", song), ("time", &at.to_string()), ("submission", "true")]).await
    }
}

#[cfg(test)]
mod tests {
    use super::read_time;

    #[test]
    fn times_are_read() {
        assert_eq!(read_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(read_time("2024-02-29T12:00:01.250Z"), Some(1_709_208_001_250));
        assert_eq!(read_time("2026-12-27T00:00:00.123456789+02:00"), Some(1_798_329_600_123));
        assert_eq!(read_time("yesterday"), None);
    }
}
