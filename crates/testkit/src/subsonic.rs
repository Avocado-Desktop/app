//! A small OpenSubsonic server with the invented songs. It listens on a port, so that what goes over the wire is tested too.
use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use avocado_innertube::server::File;
use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::header::{CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use md5::{Digest, Md5};
use serde_json::{Value, json};
use tokio::net::TcpListener;

use crate::Catalog;
use crate::lyrics::lyrics;
use crate::seed::{ALBUMS, ARTISTS, Album, Artist, Mood, TRACKS, Track};

pub const USER: &str = "mira";
pub const PASSWORD: &str = "sesame & co";
pub const KEY: &str = "key-0123456789";
/// The only song in a format that has to be converted.
pub const ODD_SONG: usize = 1;

/// What the server is like.
#[derive(Debug, Clone, Copy)]
pub struct Traits {
    /// Knows the extensions: logins in forms, API keys, and lyrics with times.
    pub open: bool,
    /// Checks passwords elsewhere, so that it needs the password itself.
    pub needs_password: bool,
    /// Sends parts of files.
    pub ranges: bool,
}
impl Default for Traits {
    fn default() -> Self {
        Self { open: true, needs_password: false, ranges: true }
    }
}

#[derive(Debug, Clone)]
pub struct Request {
    pub endpoint: String,
    /// With everything but the login, in their order.
    pub given: Vec<(String, String)>,
    /// The login was in the address.
    pub login_in_address: bool,
}
impl Request {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.given.iter().find(|(given, _)| given == name).map(|(_, value)| value.as_str())
    }
    fn all(&self, name: &str) -> impl Iterator<Item = &str> {
        self.given.iter().filter(move |(given, _)| given == name).map(|(_, value)| value.as_str())
    }
}

#[derive(Debug, Clone, Default)]
pub struct List {
    pub name: String,
    pub comment: String,
    pub owner: String,
    pub songs: Vec<String>,
}
/// What listeners did.
#[derive(Debug, Default)]
pub struct Deeds {
    /// Ids of songs, albums and artists, in the order they were starred.
    pub starred: Vec<String>,
    pub ratings: HashMap<String, u8>,
    pub lists: BTreeMap<String, List>,
    /// The song, and when it began.
    pub plays: Vec<(String, i64)>,
    pub now_playing: Option<String>,
    pub requests: Vec<Request>,
    made: usize,
}

struct Inner {
    traits: Traits,
    catalog: Catalog,
    deeds: Mutex<Deeds>,
    gone: AtomicBool,
}
/// Clones are the same. It ends with the runtime.
#[derive(Clone)]
pub struct Subsonic {
    inner: Arc<Inner>,
    pub address: String,
}
impl Subsonic {
    /// # Panics
    /// If the address can't be used.
    pub async fn start(at: SocketAddr, traits: Traits) -> Self {
        let lists = BTreeMap::from([
            ("mine".to_owned(), list("Morning", USER, &[0, 3, 5])),
            ("theirs".to_owned(), list("House party", "sam", &[8, 9])),
        ]);
        let deeds = Mutex::new(Deeds { lists, ..Deeds::default() });
        let inner = Arc::new(Inner { traits, catalog: Catalog::new(), deeds, gone: AtomicBool::default() });
        let listener = TcpListener::bind(at).await.expect("the port is free");
        let address = format!("http://{}", listener.local_addr().expect("it has an address"));
        let router = Router::new().route("/rest/{endpoint}", any(answer)).with_state(inner.clone());
        tokio::spawn(async move { axum::serve(listener, router).await });
        Self { inner, address }
    }
    pub fn deeds(&self) -> MutexGuard<'_, Deeds> {
        self.inner.deeds()
    }
    /// As if it were switched off.
    pub fn set_gone(&self, gone: bool) {
        self.inner.gone.store(gone, SeqCst);
    }
    /// The id of a song on this server.
    pub fn song(at: usize) -> &'static str {
        &TRACKS[at].video_id
    }
}

fn list(name: &str, owner: &str, songs: &[usize]) -> List {
    let songs = songs.iter().map(|at| TRACKS[*at].video_id.clone()).collect();
    List { name: name.into(), owner: owner.into(), songs, comment: String::new() }
}
fn album_id(album: &Album) -> String {
    format!("al-{}", album.id.trim_start_matches("MPREb_"))
}
fn artist_id(artist: &Artist) -> String {
    format!("ar-{}", artist.id.trim_start_matches("UC"))
}
fn album_of(track: &Track) -> &'static Album {
    ALBUMS.iter().find(|album| album.tracks().iter().any(|other| other.video_id == track.video_id)).expect("every song is on one")
}

type Failure = (u32, &'static str);
const NOT_FOUND: Failure = (70, "The requested data was not found.");

fn respond(content: Result<Value, Failure>) -> Response {
    let mut answer = json!({ "version": "1.16.1", "type": "avocado", "serverVersion": "1", "openSubsonic": true });
    match content {
        Ok(Value::Object(content)) => {
            answer["status"] = "ok".into();
            answer.as_object_mut().expect("it is one").extend(content);
        }
        Ok(_) => answer["status"] = "ok".into(),
        Err((code, message)) => {
            answer["status"] = "failed".into();
            answer["error"] = json!({ "code": code, "message": message });
        }
    }
    ([(CONTENT_TYPE, "application/json")], json!({ "subsonic-response": answer }).to_string()).into_response()
}

fn pairs(text: &str) -> Vec<(String, String)> {
    url::form_urlencoded::parse(text.as_bytes()).into_owned().collect()
}

async fn answer(
    State(inner): State<Arc<Inner>>,
    Path(endpoint): Path<String>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if inner.gone.load(SeqCst) {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    let endpoint = endpoint.trim_end_matches(".view").to_owned();
    let mut given = pairs(uri.query().unwrap_or_default());
    let is_login = |(name, _): &(String, String)| ["u", "p", "t", "s", "apiKey"].contains(&name.as_str());
    let login_in_address = given.iter().any(is_login);
    if method == Method::POST {
        if !inner.traits.open {
            return StatusCode::METHOD_NOT_ALLOWED.into_response();
        }
        given.extend(pairs(&String::from_utf8_lossy(&body)));
    }
    if endpoint == "getOpenSubsonicExtensions" {
        let known = ["formPost", "apiKeyAuthentication", "songLyrics"].map(|name| json!({ "name": name, "versions": [1] }));
        return if inner.traits.open {
            respond(Ok(json!({ "openSubsonicExtensions": known })))
        } else {
            StatusCode::NOT_FOUND.into_response()
        };
    }
    if let Err(failure) = inner.check(&given) {
        return respond(Err(failure));
    }
    given.retain(|pair| !is_login(pair));
    let request = Request { endpoint, given, login_in_address };
    inner.deeds().requests.push(request.clone());
    match request.endpoint.as_str() {
        "stream" => inner.stream(&request, &headers).await,
        "getCoverArt" => match request.get("id") {
            Some(id) if !id.is_empty() => ([(CONTENT_TYPE, "image/svg+xml")], avocado_library::cover_svg(id)).into_response(),
            _ => respond(Err(NOT_FOUND)),
        },
        _ => respond(inner.act(&request)),
    }
}

impl Inner {
    fn deeds(&self) -> MutexGuard<'_, Deeds> {
        self.deeds.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn check(&self, given: &[(String, String)]) -> Result<(), Failure> {
        const WRONG: Failure = (40, "Wrong username or password.");
        let get = |name: &str| given.iter().find(|(given, _)| given == name).map(|(_, value)| value.as_str());
        if let Some(key) = get("apiKey") {
            return match () {
                () if !self.traits.open => Err((42, "Provided authentication mechanism not supported.")),
                () if get("u").is_some() => Err((43, "Multiple conflicting authentication mechanisms provided.")),
                () if key == KEY => Ok(()),
                () => Err((44, "Invalid API key.")),
            };
        }
        let user = get("u").ok_or((10, "Required parameter is missing."))?;
        let right = if let Some(token) = get("t") {
            if self.traits.needs_password {
                return Err((41, "Token authentication not supported for LDAP users."));
            }
            let digest = Md5::digest(format!("{PASSWORD}{}", get("s").unwrap_or_default()));
            token == hex(&digest)
        } else {
            get("p") == Some(&format!("enc:{}", hex(PASSWORD.as_bytes())))
        };
        if user == USER && right { Ok(()) } else { Err(WRONG) }
    }

    // Things

    fn named(&self, artist: &Artist) -> Value {
        json!({ "id": artist_id(artist), "name": artist.name })
    }
    fn starred(&self, id: &str) -> Option<String> {
        let at = self.deeds().starred.iter().position(|starred| starred == id)?;
        Some(format!("2026-01-01T00:{:02}:{:02}.000Z", at / 60, at % 60))
    }
    fn child(&self, track: &Track) -> Value {
        let album = album_of(track);
        let odd = track.video_id == TRACKS[ODD_SONG].video_id;
        let mut child = json!({
            "id": track.video_id, "isDir": false, "title": track.title, "album": album.title, "albumId": album_id(album),
            "artist": track.artist.name, "artistId": artist_id(track.artist), "artists": [self.named(track.artist)],
            "coverArt": album_id(album), "duration": track.seconds, "year": album.year, "genre": track.artist.moods[0].title(),
            "suffix": if odd { "wma" } else { "wav" }, "contentType": if odd { "audio/x-ms-wma" } else { "audio/wav" },
            "bitRate": 705, "playCount": track.plays, "type": "music", "replayGain": { "trackGain": -9.5 },
        });
        if let Some(starred) = self.starred(&track.video_id) {
            child["starred"] = starred.into();
        }
        if let Some(rating) = self.deeds().ratings.get(&track.video_id) {
            child["userRating"] = (*rating).into();
        }
        child
    }
    fn album(&self, album: &Album) -> Value {
        let id = album_id(album);
        let mut shown = json!({
            "id": id, "name": album.title, "artist": album.artist.name, "artistId": artist_id(album.artist), "coverArt": id,
            "songCount": album.tracks().len(), "year": album.year, "created": "2025-01-01T00:00:00Z",
        });
        if let Some(starred) = self.starred(&id) {
            shown["starred"] = starred.into();
        }
        shown
    }
    fn artist(&self, artist: &Artist) -> Value {
        let id = artist_id(artist);
        let mut shown = json!({ "id": id, "name": artist.name, "coverArt": id, "albumCount": artist.albums().count() });
        if let Some(starred) = self.starred(&id) {
            shown["starred"] = starred.into();
        }
        shown
    }
    fn list(&self, id: &str, with_songs: bool) -> Option<Value> {
        let list = self.deeds().lists.get(id)?.clone();
        let mut shown = json!({
            "id": id, "name": list.name, "comment": list.comment, "owner": list.owner, "public": true,
            "songCount": list.songs.len(), "created": "2025-06-01T00:00:00Z", "coverArt": format!("pl-{id}"),
        });
        if with_songs {
            let songs = list.songs.iter().filter_map(|id| find_song(id));
            shown["entry"] = songs.map(|track| self.child(track)).collect();
        }
        Some(shown)
    }

    // Requests

    fn act(&self, request: &Request) -> Result<Value, Failure> {
        let number = |name: &str, otherwise: usize| request.get(name).and_then(|n| n.parse().ok()).unwrap_or(otherwise);
        let id = request.get("id").unwrap_or_default();
        let children = |tracks: &mut dyn Iterator<Item = &'static Track>| tracks.map(|track| self.child(track)).collect::<Value>();
        let of_genre = |genre: Option<&str>| {
            let genre = genre.map(str::to_owned);
            TRACKS.iter().filter(move |track| genre.as_ref().is_none_or(|genre| track.artist.moods[0].title() == genre))
        };
        Ok(match request.endpoint.as_str() {
            "ping" => json!({}),
            "tokenInfo" => json!({ "tokenInfo": { "username": USER } }),
            "getSong" => json!({ "song": self.child(find_song(id).ok_or(NOT_FOUND)?) }),
            "getAlbum" => {
                let album = find_album(id).ok_or(NOT_FOUND)?;
                let mut shown = self.album(album);
                shown["song"] = children(&mut album.tracks().iter());
                json!({ "album": shown })
            }
            "getArtist" => {
                let artist = find_artist(id).ok_or(NOT_FOUND)?;
                let mut shown = self.artist(artist);
                shown["album"] = artist.albums().map(|album| self.album(album)).collect();
                json!({ "artist": shown })
            }
            "getArtists" => {
                let artists: Value = ARTISTS.iter().map(|artist| self.artist(artist)).collect();
                json!({ "artists": { "index": [{ "name": "#", "artist": artists }] } })
            }
            "getArtistInfo2" => {
                let artist = find_artist(id).ok_or(NOT_FOUND)?;
                let similar = ARTISTS.iter().filter(|other| other.id != artist.id && other.shares_mood(artist.moods));
                json!({ "artistInfo2": {
                    "biography": format!("{} <a href=\"https://example.com\">Read more</a>", artist.bio),
                    "similarArtist": similar.map(|artist| self.artist(artist)).collect::<Value>(),
                } })
            }
            "getTopSongs" => {
                let name = request.get("artist").unwrap_or_default();
                let artist = ARTISTS.iter().find(|artist| artist.name == name).ok_or(NOT_FOUND)?;
                json!({ "topSongs": { "song": children(&mut artist.tracks().take(number("count", 50))) } })
            }
            "getSimilarSongs" => {
                let seed = find_song(id).ok_or(NOT_FOUND)?;
                let others = TRACKS.iter().filter(|other| other.artist.shares_mood(&seed.artist.moods[..1]));
                json!({ "similarSongs": { "song": children(&mut others.take(number("count", 50))) } })
            }
            "getSimilarSongs2" => {
                let artist = find_artist(id).ok_or(NOT_FOUND)?;
                let songs = TRACKS.iter().filter(|other| other.artist.shares_mood(artist.moods));
                json!({ "similarSongs2": { "song": children(&mut songs.take(number("count", 50))) } })
            }
            "getRandomSongs" => {
                json!({ "randomSongs": { "song": children(&mut of_genre(request.get("genre")).take(number("size", 10))) } })
            }
            "getSongsByGenre" => {
                json!({ "songsByGenre": { "song": children(&mut of_genre(request.get("genre")).take(number("count", 10))) } })
            }
            "getGenres" => {
                let count = |mood: Mood| TRACKS.iter().filter(|track| track.artist.moods[0] == mood).count();
                let genres = Mood::ALL.map(|mood| json!({ "value": mood.title(), "songCount": count(mood), "albumCount": 1 }));
                json!({ "genres": { "genre": genres } })
            }
            "getAlbumList2" => {
                let kind = request.get("type").ok_or((10, "Required parameter is missing."))?;
                let genre = request.get("genre");
                let albums = ALBUMS.iter().filter(|album| match kind {
                    "starred" => self.starred(&album_id(album)).is_some(),
                    "byGenre" => Some(album.artist.moods[0].title()) == genre,
                    _ => true,
                });
                let albums = albums.skip(number("offset", 0)).take(number("size", 10).min(500));
                json!({ "albumList2": { "album": albums.map(|album| self.album(album)).collect::<Value>() } })
            }
            "search3" => {
                let query = request.get("query").unwrap_or_default().to_lowercase();
                let hit = |name: &str| name.to_lowercase().contains(&query);
                let artists = ARTISTS.iter().filter(|artist| hit(&artist.name)).take(number("artistCount", 20));
                let albums = ALBUMS.iter().filter(|album| hit(&album.title)).take(number("albumCount", 20));
                let songs = TRACKS.iter().filter(|track| hit(&track.title) || hit(&track.artist.name));
                let songs = songs.skip(number("songOffset", 0)).take(number("songCount", 20));
                json!({ "searchResult3": {
                    "artist": artists.map(|artist| self.artist(artist)).collect::<Value>(),
                    "album": albums.map(|album| self.album(album)).collect::<Value>(),
                    "song": songs.map(|track| self.child(track)).collect::<Value>(),
                } })
            }
            "getStarred2" => json!({ "starred2": {
                "artist": ARTISTS.iter().filter(|a| self.starred(&artist_id(a)).is_some()).map(|a| self.artist(a)).collect::<Value>(),
                "album": ALBUMS.iter().filter(|a| self.starred(&album_id(a)).is_some()).map(|a| self.album(a)).collect::<Value>(),
                "song": TRACKS.iter().filter(|t| self.starred(&t.video_id).is_some()).map(|t| self.child(t)).collect::<Value>(),
            } }),
            "star" | "unstar" => {
                let ids: Vec<_> = ["id", "albumId", "artistId"].iter().flat_map(|name| request.all(name)).map(str::to_owned).collect();
                let mut deeds = self.deeds();
                deeds.starred.retain(|starred| !ids.contains(starred));
                if request.endpoint == "star" {
                    deeds.starred.extend(ids);
                }
                json!({})
            }
            "setRating" => {
                find_song(id).ok_or(NOT_FOUND)?;
                match number("rating", 0) as u8 {
                    0 => _ = self.deeds().ratings.remove(id),
                    stars => _ = self.deeds().ratings.insert(id.into(), stars),
                }
                json!({})
            }
            "scrobble" => {
                find_song(id).ok_or(NOT_FOUND)?;
                let mut deeds = self.deeds();
                if request.get("submission") == Some("false") {
                    deeds.now_playing = Some(id.into());
                } else {
                    deeds.plays.push((id.into(), request.get("time").and_then(|time| time.parse().ok()).unwrap_or_default()));
                }
                json!({})
            }
            "getPlaylists" => {
                let ids: Vec<_> = self.deeds().lists.keys().cloned().collect();
                json!({ "playlists": { "playlist": ids.iter().filter_map(|id| self.list(id, false)).collect::<Value>() } })
            }
            "getPlaylist" => json!({ "playlist": self.list(id, true).ok_or(NOT_FOUND)? }),
            "createPlaylist" => {
                let id = {
                    let mut deeds = self.deeds();
                    deeds.made += 1;
                    let id = format!("new{}", deeds.made);
                    let name = request.get("name").ok_or((10, "Required parameter is missing."))?.into();
                    let songs = request.all("songId").map(str::to_owned).collect();
                    deeds.lists.insert(id.clone(), List { name, owner: USER.into(), songs, comment: String::new() });
                    id
                };
                json!({ "playlist": self.list(&id, true) })
            }
            "updatePlaylist" | "deletePlaylist" => {
                let id = request.get("playlistId").unwrap_or(id);
                let mut deeds = self.deeds();
                let list = deeds.lists.get_mut(id).ok_or(NOT_FOUND)?;
                if list.owner != USER {
                    return Err((50, "User is not authorized for the given operation."));
                }
                if request.endpoint == "deletePlaylist" {
                    deeds.lists.remove(id);
                    return Ok(json!({}));
                }
                if let Some(name) = request.get("name") {
                    list.name = name.into();
                }
                if let Some(comment) = request.get("comment") {
                    list.comment = comment.into();
                }
                let gone: Vec<usize> = request.all("songIndexToRemove").filter_map(|at| at.parse().ok()).collect();
                let kept = std::mem::take(&mut list.songs).into_iter().enumerate().filter(|(at, _)| !gone.contains(at));
                list.songs = kept.map(|(_, id)| id).chain(request.all("songIdToAdd").map(str::to_owned)).collect();
                json!({})
            }
            "getLyricsBySongId" if self.traits.open => {
                let track = find_song(id).ok_or(NOT_FOUND)?;
                let words: Vec<_> = lyrics(&track.title).unwrap_or_default().lines().collect();
                let lines = words.iter().zip(0..).map(|(line, at)| json!({ "start": 5000 + 4000 * at, "value": line }));
                let lines: Value = lines.collect();
                let all = if words.is_empty() { json!([]) } else { json!([{ "lang": "en", "synced": true, "line": lines }]) };
                json!({ "lyricsList": { "structuredLyrics": all } })
            }
            "getLyrics" => {
                let words = lyrics(request.get("title").unwrap_or_default());
                json!({ "lyrics": words.map_or(json!({}), |words| json!({ "value": words })) })
            }
            _ => return Err((0, "This is only for tests, and doesn't know that.")),
        })
    }

    async fn stream(&self, request: &Request, headers: &HeaderMap) -> Response {
        let id = request.get("id").unwrap_or_default();
        let Some(song) = self.catalog.song(id) else { return respond(Err(NOT_FOUND)) };
        let len = song.len() as usize;
        let read = |from: usize, to: usize| {
            let mut bytes = Vec::with_capacity(to - from);
            while bytes.len() < to - from {
                bytes.extend(song.part((from + bytes.len()) as u64, to - from - bytes.len()));
            }
            bytes
        };
        let kind = (CONTENT_TYPE, "audio/wav".to_owned());
        // What is converted has no known end
        if request.get("format") == Some("mp3") {
            let bytes = read(0, len);
            let parts = bytes.chunks(1 << 18).map(|part| Ok::<_, std::io::Error>(Bytes::copy_from_slice(part))).collect::<Vec<_>>();
            return ([kind], Body::from_stream(futures::stream::iter(parts))).into_response();
        }
        let range = headers.get(RANGE).and_then(|range| range.to_str().ok()?.strip_prefix("bytes=")?.split_once('-'));
        let range = range.and_then(|(from, to)| Some((from.parse::<usize>().ok()?, to.parse::<usize>().ok()?)));
        match range.filter(|_| self.traits.ranges) {
            Some((from, to)) if from <= to && from < len => {
                let to = (to + 1).min(len);
                let headers = [kind, (CONTENT_RANGE, format!("bytes {from}-{}/{len}", to - 1))];
                (StatusCode::PARTIAL_CONTENT, headers, read(from, to)).into_response()
            }
            Some(_) => StatusCode::RANGE_NOT_SATISFIABLE.into_response(),
            None => ([kind, (CONTENT_LENGTH, len.to_string())], read(0, len)).into_response(),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
fn find_song(id: &str) -> Option<&'static Track> {
    TRACKS.iter().find(|track| track.video_id == id)
}
fn find_album(id: &str) -> Option<&'static Album> {
    ALBUMS.iter().find(|album| album_id(album) == id)
}
fn find_artist(id: &str) -> Option<&'static Artist> {
    ARTISTS.iter().find(|artist| artist_id(artist) == id)
}
