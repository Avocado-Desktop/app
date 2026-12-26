//! Finds songs, albums, artists and playlists in any answer.
use avocado_library::{Album, Artist, Link, Playlist, Song};
use serde_json::{Value, json};

use crate::store::Facts;

/// Widths of covers that pages ask for.
const SIZES: [u32; 4] = [60, 120, 226, 544];

/// `browse_id`: of the page that the answer is, if it is one.
pub fn harvest(answer: &Value, browse_id: Option<&str>) -> Facts {
    let mut facts = Facts::default();
    let album = browse_id.filter(|id| id.starts_with("MPREb")).and_then(|id| album_page(answer, id));
    walk(answer, album.as_ref(), &mut facts);
    facts.albums.extend(album);
    match browse_id {
        Some(id) if id.starts_with("UC") => facts.artists.extend(artist_page(answer, id)),
        Some(id) => facts.playlists.extend(id.strip_prefix("VL").and_then(|id| playlist_page(answer, id))),
        None => {}
    }
    facts
}

fn walk(node: &Value, album: Option<&Album>, facts: &mut Facts) {
    match node {
        Value::Array(items) => items.iter().for_each(|item| walk(item, album, facts)),
        Value::Object(fields) => {
            for (name, value) in fields {
                match name.as_str() {
                    "playlistPanelVideoRenderer" => facts.songs.extend(queue_row(value)),
                    "musicResponsiveListItemRenderer" => row(value, album, facts),
                    "musicTwoRowItemRenderer" => card(value, facts),
                    _ => walk(value, album, facts),
                }
            }
        }
        _ => {}
    }
}

fn runs(text: &Value) -> &[Value] {
    text.get("runs").and_then(Value::as_array).map_or(&[], Vec::as_slice)
}
pub fn plain(text: &Value) -> String {
    let simple = text.get("simpleText").and_then(Value::as_str);
    simple.map_or_else(|| runs(text).iter().filter_map(|run| run.get("text")?.as_str()).collect(), Into::into)
}
fn page_of(node: &Value) -> Option<&str> {
    node.pointer("/navigationEndpoint/browseEndpoint/browseId")?.as_str()
}
fn seconds(text: &str) -> Option<u32> {
    let parts: Option<Vec<u32>> = text.split(':').map(|part| part.parse().ok()).collect();
    parts.filter(|parts| (2..=3).contains(&parts.len())).map(|parts| parts.iter().fold(0, |total, part| total * 60 + part))
}
fn is_year(text: &str) -> bool {
    text.len() == 4 && text.bytes().all(|b| b.is_ascii_digit())
}
fn is_explicit(badges: Option<&Value>) -> bool {
    let badges = badges.and_then(Value::as_array).into_iter().flatten();
    badges.filter_map(|badge| badge.pointer("/musicInlineBadgeRenderer/icon/iconType")).any(|icon| icon == "MUSIC_EXPLICIT_BADGE")
}

/// What a line below a title says.
#[derive(Default)]
struct Byline {
    artists: Vec<Link>,
    album: Option<Link>,
    year: Option<String>,
    seconds: Option<u32>,
}
impl Byline {
    fn read<'a>(runs: impl IntoIterator<Item = &'a Value>) -> Self {
        let mut byline = Self::default();
        for run in runs {
            let name = run["text"].as_str().unwrap_or_default().trim();
            match page_of(run) {
                Some(id) if id.starts_with("UC") => byline.artists.push(Link::new(name, id)),
                Some(id) if id.starts_with("MPREb") => byline.album = Some(Link::new(name, id)),
                Some(_) => {}
                None if is_year(name) => byline.year = Some(name.into()),
                None => byline.seconds = seconds(name).or(byline.seconds),
            }
        }
        byline
    }
}

/// `node` holds `thumbnails`, or a renderer that does.
fn cover(node: Option<&Value>) -> Value {
    let Some(node) = node else { return Value::Null };
    let list = node.get("thumbnails").or_else(|| node.pointer("/musicThumbnailRenderer/thumbnail/thumbnails"));
    let Some(list) = list.and_then(Value::as_array).filter(|list| !list.is_empty()) else { return Value::Null };
    let largest = list.last().and_then(|last| last["url"].as_str()).unwrap_or_default();
    // These can be had in any size, and lists only mention the small ones
    match largest.rsplit_once("=w").filter(|(base, _)| base.contains("googleusercontent.com/")) {
        Some((base, options)) => {
            let rest = options.split('-').skip(2).map(|option| format!("-{option}")).collect::<String>();
            let sizes = SIZES.map(|size| json!({ "url": format!("{base}=w{size}-h{size}{rest}"), "width": size, "height": size }));
            json!({ "thumbnails": sizes })
        }
        None => json!({ "thumbnails": list }),
    }
}

fn queue_row(row: &Value) -> Option<Song> {
    let byline = Byline::read(runs(&row["longBylineText"]));
    let mut artists = byline.artists;
    // Not every artist has a page
    if artists.is_empty() {
        artists.extend(Some(plain(&row["shortBylineText"])).filter(|name| !name.is_empty()).map(|name| Link { name, id: None }));
    }
    Some(Song {
        video_id: row["videoId"].as_str()?.into(),
        title: Some(plain(&row["title"])).filter(|title| !title.is_empty())?,
        seconds: seconds(&plain(&row["lengthText"])),
        artists,
        album: byline.album,
        year: byline.year,
        cover: cover(row.get("thumbnail")),
        explicit: is_explicit(row.get("badges")),
    })
}

/// A row of a list or of search results. Those of an album leave out what its header says.
fn row(row: &Value, album: Option<&Album>, facts: &mut Facts) {
    let columns = row["flexColumns"].as_array().map_or(&[][..], Vec::as_slice);
    let texts: Vec<_> = columns.iter().map(|column| &column["musicResponsiveListItemFlexColumnRenderer"]["text"]).collect();
    let Some((title, others)) = texts.split_first() else { return };
    let title = plain(title);
    let cover = cover(row.get("thumbnail"));
    let about: Vec<_> = others.iter().flat_map(|text| runs(text)).collect();
    if title.is_empty() {
        return;
    }
    let Some(video_id) = row.pointer("/playlistItemData/videoId").and_then(Value::as_str) else {
        return page(row, title, &about, cover, facts);
    };
    let byline = Byline::read(about);
    let length = row.pointer("/fixedColumns/0/musicResponsiveListItemFixedColumnRenderer/text").map(plain);
    let mut song = Song {
        video_id: video_id.into(),
        title,
        seconds: length.and_then(|length| seconds(&length)).or(byline.seconds),
        artists: byline.artists,
        album: byline.album,
        year: byline.year,
        cover,
        explicit: is_explicit(row.get("badges")),
    };
    if let Some(album) = album {
        song.album = Some(Link::new(&album.title, &album.id));
        song.year.clone_from(&album.year);
        song.cover = album.cover.clone();
        if song.artists.is_empty() {
            song.artists.clone_from(&album.artists);
        }
    }
    facts.songs.push(song);
}

fn card(card: &Value, facts: &mut Facts) {
    let title = plain(&card["title"]);
    let about: Vec<_> = runs(&card["subtitle"]).iter().collect();
    let cover = cover(card.get("thumbnailRenderer"));
    if title.is_empty() {
        return;
    }
    let Some(video_id) = card.pointer("/navigationEndpoint/watchEndpoint/videoId").and_then(Value::as_str) else {
        return page(card, title, &about, cover, facts);
    };
    let Byline { artists, album, year, seconds } = Byline::read(about);
    let explicit = is_explicit(card.get("subtitleBadges"));
    facts.songs.push(Song { video_id: video_id.into(), title, seconds, artists, album, year, cover, explicit });
}

/// Anything with a page of its own.
fn page(node: &Value, title: String, about: &[&Value], cover: Value, facts: &mut Facts) {
    let Some(id) = page_of(node) else { return };
    let groups: Vec<String> =
        about.split(|run| run["text"] == " • ").map(|part| part.iter().filter_map(|run| run["text"].as_str()).collect()).collect();
    if id.starts_with("UC") {
        let audience = groups.last().filter(|text| text.bytes().any(|b| b.is_ascii_digit())).cloned();
        facts.artists.push(Artist { id: id.into(), name: title, audience, cover });
    } else if id.starts_with("MPREb") {
        let Some(playlist_id) = queued_list(node) else { return };
        let Byline { artists, year, .. } = Byline::read(about.iter().copied());
        facts.albums.push(Album { id: id.into(), playlist_id, title, year, artists, cover });
    } else if let Some(id) = id.strip_prefix("VL") {
        let count = groups.last().and_then(|text| song_count(text));
        let owner = groups.into_iter().rfind(|text| text != "Playlist" && song_count(text).is_none());
        // Some cards list artists instead of whose it is
        let owner = owner.filter(|owner| !owner.contains(", ") && !owner.ends_with(" views")).unwrap_or_default();
        facts.playlists.push(Playlist { id: id.into(), title, owner, count, cover, ..Playlist::default() });
    }
}
fn song_count(text: &str) -> Option<usize> {
    let number = text.strip_suffix(" songs").or_else(|| text.strip_suffix(" tracks")).or_else(|| text.strip_suffix(" song"))?;
    number.replace(',', "").parse().ok()
}

/// The songs that the menu of something would put into the queue.
pub fn queued_list(node: &Value) -> Option<String> {
    let items = node.pointer("/menu/menuRenderer/items")?.as_array()?;
    let target = |item: &Value| {
        let list = item.pointer("/menuServiceItemRenderer/serviceEndpoint/queueAddEndpoint/queueTarget/playlistId")?;
        list.as_str().map(Into::into)
    };
    items.iter().find_map(target)
}

/// The first `name` anywhere in it.
pub fn find<'a>(node: &'a Value, name: &str) -> Option<&'a Value> {
    match node {
        Value::Array(items) => items.iter().find_map(|item| find(item, name)),
        Value::Object(fields) => fields.get(name).or_else(|| fields.values().find_map(|value| find(value, name))),
        _ => None,
    }
}

/// Which list the play button of a header plays.
pub fn played_list(header: &Value) -> Option<&str> {
    let buttons = header.get("buttons")?.as_array()?;
    let play = buttons.iter().find_map(|button| button.pointer("/musicPlayButtonRenderer/playNavigationEndpoint"))?;
    play.pointer("/watchPlaylistEndpoint/playlistId").or_else(|| play.pointer("/watchEndpoint/playlistId"))?.as_str()
}

fn album_page(answer: &Value, id: &str) -> Option<Album> {
    let header = find(answer, "musicResponsiveHeaderRenderer")?;
    let artists = Byline::read(runs(&header["straplineTextOne"])).artists;
    let bare = || Some(plain(&header["straplineTextOne"])).filter(|name| !name.is_empty()).map(|name| Link { name, id: None });
    Some(Album {
        id: id.into(),
        playlist_id: played_list(header)?.into(),
        title: plain(&header["title"]),
        year: Byline::read(runs(&header["subtitle"])).year,
        artists: if artists.is_empty() { bare().into_iter().collect() } else { artists },
        cover: cover(header.get("thumbnail")),
    })
}
fn artist_page(answer: &Value, id: &str) -> Option<Artist> {
    let header = answer.pointer("/header/musicImmersiveHeaderRenderer").or_else(|| answer.pointer("/header/musicVisualHeaderRenderer"))?;
    let audience = header.get("monthlyListenerCount").map(plain).filter(|text| !text.is_empty());
    Some(Artist { id: id.into(), name: plain(&header["title"]), audience, cover: cover(header.get("thumbnail")) })
}
fn playlist_page(answer: &Value, id: &str) -> Option<Playlist> {
    let header = find(answer, "musicResponsiveHeaderRenderer")?;
    let count = plain(&header["secondSubtitle"]).split(" • ").find_map(song_count);
    let owner = header.get("straplineTextOne").map(plain).unwrap_or_default();
    Some(Playlist {
        id: id.into(),
        title: plain(&header["title"]),
        owner,
        count,
        cover: cover(header.get("thumbnail")),
        ..Playlist::default()
    })
}

#[cfg(test)]
mod tests {
    use avocado_testkit::Catalog;

    use super::*;

    fn browse(id: &str) -> Value {
        Catalog::new().respond("browse", json!({ "browseId": id }).as_object().unwrap(), "").unwrap()
    }

    #[test]
    fn an_album_page_tells_everything_about_its_songs() {
        let facts = harvest(&browse("MPREb_lobbymusic"), Some("MPREb_lobbymusic"));
        let album = facts.albums.iter().find(|album| album.id == "MPREb_lobbymusic").unwrap();
        assert_eq!(
            (album.playlist_id.as_str(), album.title.as_str(), album.year.as_deref()),
            ("OLAK5uy_lobbymusic", "Lobby Music", Some("2024"))
        );
        assert_eq!(album.artists, [Link::new("The Night Porters", "UCthenightporters")]);
        assert_eq!(facts.songs.len(), 5);
        let song = &facts.songs[0];
        assert_eq!((song.title.as_str(), song.seconds), ("Key Card", Some(222)));
        assert_eq!((&song.artists, song.album.as_ref()), (&album.artists, Some(&Link::new("Lobby Music", "MPREb_lobbymusic"))));
        assert_eq!(song.cover, album.cover);
        // From the shelf below
        assert!(facts.albums.iter().any(|album| album.title == "Continental"));
    }

    #[test]
    fn other_pages_tell_about_artists_and_playlists() {
        let facts = harvest(&browse("UCgantry"), Some("UCgantry"));
        let own = facts.artists.last().unwrap();
        assert_eq!((own.name.as_str(), own.audience.as_deref()), ("Gantry", Some("940K monthly audience")));
        assert!(facts.artists.len() > 1 && facts.songs.iter().all(|song| song.seconds.is_some() && song.album.is_some()));
        let facts = harvest(&browse("VLPLinboxzero"), Some("VLPLinboxzero"));
        assert_eq!((facts.playlists[0].title.as_str(), facts.playlists[0].count), ("Inbox Zero", Some(16)));
    }

    #[test]
    fn covers_come_in_every_size() {
        let row =
            json!({ "thumbnails": [{ "url": "https://yt3.googleusercontent.com/a=b=w120-h120-l90-rj", "width": 120, "height": 120 }] });
        let covers = cover(Some(&row));
        let last = covers["thumbnails"].as_array().unwrap().last().unwrap();
        assert_eq!(last["url"], "https://yt3.googleusercontent.com/a=b=w544-h544-l90-rj");
        let video = json!({ "thumbnails": [{ "url": "https://i.ytimg.com/vi/x/hqdefault.jpg", "width": 400, "height": 225 }] });
        assert_eq!(cover(Some(&video)), video);
        assert_eq!(cover(None), Value::Null);
    }

    #[test]
    fn times_and_counts() {
        assert_eq!(["3:59", "1:02:03", "1999", "2.4B plays", "1:2:3:4"].map(seconds), [Some(239), Some(3723), None, None, None]);
        assert_eq!(["1,234 songs", "1 song", "12 views"].map(song_count), [Some(1234), Some(1), None]);
    }
}
