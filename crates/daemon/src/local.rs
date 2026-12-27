//! The listener's library. Its pages are made here, from what is kept here. If a server has the library, that is a copy: changes go to
//! the server first.
use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

use avocado_innertube::server::{Body, Reply, Server};
use avocado_library::{
    LIKED_ID, LikeStatus, Playlist, PlaylistKind, Request, Song, Target,
    build::{
        atoms::SHUFFLE,
        containers::Carousel,
        items::{album_card, artist_card, queue_item, track_row},
    },
    decode_token, drawn, encode_token, pages,
};
use rand::seq::{IndexedRandom, SliceRandom};
use serde_json::{Value, json};
use tokio::time::sleep;

use crate::{
    harvest::harvest,
    overlay,
    server::{Fault, Subsonic},
    settings::Choices,
    store::{Collected, Facts, Store},
    tasks::{Item, Part},
};

const TABS: &str = "/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs";
const SECTIONS: &str = "/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents";
const HOME: &str = "FEmusic_home";
/// The most that the server is asked about at once.
const BATCH: usize = 50;
/// Of many requests in a row.
const BETWEEN: Duration = Duration::from_millis(100);
/// On the home page.
const LISTEN_AGAIN: usize = 20;
/// Albums or artists that are shown at once, if a server has them all.
const SHOWN: usize = 200;
const ALBUMS: &str = "FEmusic_liked_albums";
const ARTISTS: &str = "FEmusic_library_corpus_track_artists";

pub struct Local {
    server: Arc<dyn Server>,
    /// The same, if it holds the library.
    account: Option<Arc<Subsonic>>,
    store: Arc<Store>,
    /// Counts when changes begin and end, so that a copy from in between isn't taken for the truth.
    changes: AtomicUsize,
}

fn done(ok: bool) -> Reply {
    if ok { Reply::ok(json!({ "status": "STATUS_SUCCEEDED" })) } else { Reply::not_found() }
}

/// Whether the server had an answer. An error if it can't give any right now. 500 isn't one: YouTube says that, or 404, for songs
/// that are gone.
fn serious(reply: Reply) -> Result<bool, String> {
    if reply.status == 429 || reply.status > 500 {
        let message = reply.json.pointer("/error/message").and_then(Value::as_str);
        return Err(message.unwrap_or("The server doesn’t answer.").into());
    }
    Ok(reply.is_ok())
}

impl Local {
    pub fn new(server: Arc<dyn Server>, account: Option<Arc<Subsonic>>, store: Arc<Store>) -> Self {
        Self { server, account, store, changes: AtomicUsize::default() }
    }

    /// None if the server has to be asked.
    pub async fn answer(&self, endpoint: &str, body: &Body) -> Option<Reply> {
        let request = Request(body);
        if let Some(account) = &self.account {
            if let Some(changed) = self.change(account, endpoint, request).await {
                return Some(changed);
            }
            if let Some(part) = request.text("continuation").and_then(|token| self.more(token)) {
                return Some(part);
            }
        }
        Some(match endpoint {
            "guide" => Reply::ok(pages::guide(&self.playlists().await)),
            "browse" => self.browse(request.text("browseId")?).await?,
            "next" => self.next(request).await?,
            "music/get_queue" => {
                let id = request.text("playlistId")?;
                let songs = self.songs(&self.listed(id)?).await;
                if songs.is_empty() { Reply::not_found() } else { Reply::ok(pages::queue_datas(&self.store.marks(), &songs, Some(id))) }
            }
            "like/like" => self.rate(request.target(), LikeStatus::Like),
            "like/dislike" => self.rate(request.target(), LikeStatus::Dislike),
            "like/removelike" => self.rate(request.target(), LikeStatus::Indifferent),
            "subscription/subscribe" => done(self.store.subscribe(&request.texts("channelIds"), true)),
            "subscription/unsubscribe" => done(self.store.subscribe(&request.texts("channelIds"), false)),
            "playlist/get_add_to_playlist" => Reply::ok(self.options(request.itself()).await),
            "playlist/create" => {
                let (title, description) = (request.text("title").unwrap_or_default(), request.text("description").unwrap_or_default());
                match self.store.create_playlist(title, description, &request.texts("videoIds")) {
                    Some(id) => Reply::ok(json!({ "status": "STATUS_SUCCEEDED", "playlistId": id })),
                    None => done(false),
                }
            }
            "playlist/delete" => done(self.store.delete_playlist(request.text("playlistId").unwrap_or_default())),
            "browse/edit_playlist" => {
                done(self.store.edit_playlist(request.text("playlistId").unwrap_or_default(), &request.playlist_actions()))
            }
            // Of a menu that was made here
            "share/get_share_panel" => {
                Reply::ok(pages::share_panel(request.text("serializedSharedEntity").unwrap_or_default(), self.server.origin())?)
            }
            _ => return None,
        })
    }

    // With an account

    /// None if it isn't about a change.
    async fn change(&self, account: &Subsonic, endpoint: &str, request: Request<'_>) -> Option<Reply> {
        const CHANGES: [&str; 8] = [
            "like/like",
            "like/dislike",
            "like/removelike",
            "subscription/subscribe",
            "subscription/unsubscribe",
            "playlist/create",
            "playlist/delete",
            "browse/edit_playlist",
        ];
        if !CHANGES.contains(&endpoint) {
            return None;
        }
        self.changes.fetch_add(1, SeqCst);
        let changed = self.change_there(account, endpoint, request).await;
        self.changes.fetch_add(1, SeqCst);
        Some(match changed {
            Ok(reply) => reply,
            Err(Fault::Unreachable) => Reply::failure(502, "Your music server can’t be reached, so nothing was changed.", "UNAVAILABLE"),
            Err(fault) => fault.into(),
        })
    }
    async fn change_there(&self, account: &Subsonic, endpoint: &str, request: Request<'_>) -> Result<Reply, Fault> {
        let playlist = request.text("playlistId").unwrap_or_default();
        Ok(match endpoint {
            "subscription/subscribe" | "subscription/unsubscribe" => {
                let (artists, on) = (request.texts("channelIds"), endpoint == "subscription/subscribe");
                account.subscribe(&artists, on).await?;
                done(self.store.subscribe(&artists, on))
            }
            "playlist/create" => {
                let title = request.text("title").unwrap_or_default().trim();
                let (about, songs) = (request.text("description").unwrap_or_default().trim(), request.texts("videoIds"));
                if title.is_empty() {
                    return Ok(done(false));
                }
                let id = account.create_playlist(title, about, &songs).await?;
                self.store.put_playlist(&id, title, about, &songs);
                Reply::ok(json!({ "status": "STATUS_SUCCEEDED", "playlistId": id }))
            }
            "playlist/delete" | "browse/edit_playlist" if !self.store.marks().is_own(playlist) => done(false),
            "playlist/delete" => {
                account.delete_playlist(playlist).await?;
                done(self.store.delete_playlist(playlist))
            }
            "browse/edit_playlist" => {
                let actions = request.playlist_actions();
                account.edit_playlist(playlist, &actions).await?;
                done(self.store.edit_playlist(playlist, &actions))
            }
            _ => {
                let status = match endpoint {
                    "like/like" => LikeStatus::Like,
                    "like/dislike" => LikeStatus::Dislike,
                    _ => LikeStatus::Indifferent,
                };
                match request.target() {
                    Target { video_id: Some(id), .. } => {
                        account.rate(id, self.store.marks().like_status(id), status, self.dislikes_as_star()).await?;
                    }
                    Target { playlist_id: Some(id), .. } => account.save(id, status == LikeStatus::Like).await?,
                    Target { .. } => {}
                }
                self.rate(request.target(), status)
            }
        })
    }
    pub fn dislikes_as_star(&self) -> bool {
        Choices::load(&self.store).preferences.dislikes_as_star
    }

    /// See [`Session::copy`](crate::session::Session::copy).
    pub async fn copy(&self, part: &Part) -> Result<Vec<Part>, Fault> {
        let Some(account) = &self.account else { return Ok(vec![]) };
        loop {
            let before = self.changes.load(SeqCst);
            let unchanged = || self.changes.load(SeqCst) == before && before.is_multiple_of(2);
            match part {
                Part::Artists => {
                    let artists = account.artists().await?;
                    let ids: Vec<_> = artists.iter().map(|artist| artist.id.as_str()).collect();
                    self.store.collect(Collected::Artists, 0, &ids, true);
                    self.store.know(&Facts { artists, ..Facts::default() });
                }
                Part::Albums(from) => {
                    let albums = account.all_albums(*from).await?;
                    let ids: Vec<_> = albums.iter().map(|album| album.playlist_id.as_str()).collect();
                    self.store.collect(Collected::Albums, *from, &ids, ids.is_empty());
                    let next = from + ids.len();
                    self.store.know(&Facts { albums, ..Facts::default() });
                    return Ok(if next > *from { vec![Part::Albums(next)] } else { vec![] });
                }
                Part::Starred => {
                    let starred = account.starred().await?;
                    if unchanged() {
                        self.store.set_starred(&starred);
                        return Ok(vec![]);
                    }
                    sleep(BETWEEN).await;
                    continue;
                }
                Part::Playlists => {
                    let lists = account.playlists().await?;
                    if unchanged() {
                        self.store.set_playlists(&lists);
                        let own = lists.into_iter().filter(|(list, _)| list.kind == PlaylistKind::Own);
                        return Ok(own.map(|(list, _)| Part::List(list.id)).collect());
                    }
                    sleep(BETWEEN).await;
                    continue;
                }
                Part::List(id) => {
                    let songs = match account.playlist_songs(id).await {
                        // It was deleted, which the next look at all of them shows
                        Err(fault) if fault.is_missing() => return Ok(vec![]),
                        songs => songs?,
                    };
                    if unchanged() {
                        self.store.set_playlist_songs(id, &songs.iter().map(|song| song.video_id.as_str()).collect::<Vec<_>>());
                        self.store.know(&Facts { songs, ..Facts::default() });
                        return Ok(vec![]);
                    }
                    sleep(BETWEEN).await;
                    continue;
                }
                Part::Songs(from) => {
                    if !self.dislikes_as_star() {
                        return Ok(vec![]);
                    }
                    let Some(songs) = account.all_songs(*from).await? else { return Ok(vec![]) };
                    let next = from + songs.len();
                    let bad: Vec<_> = songs.into_iter().filter(|(_, one_star)| *one_star).map(|(song, _)| song).collect();
                    if !bad.is_empty() {
                        self.store.dislike_too(&bad.iter().map(|song| song.video_id.as_str()).collect::<Vec<_>>());
                        self.store.know(&Facts { songs: bad, ..Facts::default() });
                    }
                    return Ok(vec![Part::Songs(next)]);
                }
            }
            return Ok(vec![]);
        }
    }

    /// Everything on the server, a part at a time. The next part comes by its token.
    fn all(&self, page: &str, from: usize) -> Option<(Vec<Value>, Option<Value>)> {
        self.account.as_ref()?;
        let marks = self.store.marks();
        let (items, count) = match page {
            ALBUMS => {
                let ids = self.store.collected(Collected::Albums, from, SHOWN);
                let albums = ids.iter().filter_map(|id| self.store.album(id));
                (albums.map(|album| album_card(&marks, &album)).collect::<Vec<_>>(), ids.len())
            }
            ARTISTS => {
                let ids = self.store.collected(Collected::Artists, from, SHOWN);
                let artists = ids.iter().filter_map(|id| self.store.artist(id));
                (artists.map(|artist| artist_card(&artist)).collect(), ids.len())
            }
            _ => return None,
        };
        let token = || encode_token(&json!({ "page": page, "from": from + SHOWN }));
        let more = (count == SHOWN).then(|| json!([{ "nextContinuationData": { "continuation": token() } }]));
        (!items.is_empty()).then_some((items, more))
    }
    fn more(&self, token: &str) -> Option<Reply> {
        let token = decode_token(token)?;
        let from = usize::try_from(token["from"].as_u64()?).ok()?;
        let page = token["page"].as_str().filter(|page| [ALBUMS, ARTISTS].contains(page))?;
        let (items, more) = self.all(page, from).unwrap_or_default();
        let grid = json!({ "items": items, "continuations": more });
        Some(Reply::ok(json!({ "continuationContents": { "gridContinuation": grid } })))
    }

    fn rate(&self, target: Target, status: LikeStatus) -> Reply {
        done(match target {
            Target { video_id: Some(id), .. } => self.store.rate(id, status),
            Target { playlist_id: Some(id), .. } => self.store.save(id, status == LikeStatus::Like),
            Target { .. } => false,
        })
    }

    // What things are

    /// In their order. The server is asked about those that aren't known well enough.
    pub async fn songs(&self, ids: &[String]) -> Vec<Song> {
        // Without an answer, what is known has to do
        let _ = self.look_up_songs(ids.iter()).await;
        let unknown = |id: &String| Song { video_id: id.clone(), title: "Unknown song".into(), cover: drawn(id), ..Song::default() };
        ids.iter().map(|id| self.store.song(id, true).unwrap_or_else(|| unknown(id))).collect()
    }
    /// Whose songs, lists and artists aren't known well enough to be shown.
    pub fn unknown(&self) -> Vec<Item> {
        let own = self.store.own_playlists().into_iter().flat_map(|list| self.store.own_playlist_songs(&list.id));
        let mut seen = HashSet::new();
        let songs = self.store.liked().into_iter().chain(own).filter(|id| seen.insert(id.clone()));
        let songs = songs.filter(|id| self.store.song(id, false).is_none()).map(Item::Song);
        let is_known = |id: &String| self.store.album(id).is_some() || self.store.playlist(id).is_some();
        let lists = self.store.saved().into_iter().filter(|id| !is_known(id)).map(Item::List);
        let artists = self.store.subscribed().into_iter().filter(|id| self.store.artist(id).is_none()).map(Item::Artist);
        songs.chain(lists).chain(artists).collect()
    }
    /// See [`Session::find_out`](crate::session::Session::find_out).
    pub async fn find_out(&self, items: &[Item]) -> Result<Vec<bool>, String> {
        self.look_up_songs(items.iter().filter_map(|item| if let Item::Song(id) = item { Some(id) } else { None })).await?;
        let mut known = vec![];
        for item in items {
            known.push(match item {
                Item::Song(id) => self.store.song(id, true).is_some(),
                Item::List(id) => {
                    serious(self.look_up_page(&format!("VL{id}")).await)?;
                    self.store.album(id).is_some() || self.store.playlist(id).is_some()
                }
                Item::Artist(id) => {
                    serious(self.look_up_page(id).await)?;
                    self.store.artist(id).is_some()
                }
            });
        }
        Ok(known)
    }
    /// What the server said, without its answer.
    async fn look_up(&self, endpoint: &str, body: Value, browse_id: Option<&str>) -> Reply {
        let Value::Object(body) = body else { return Reply::not_found() };
        let mut reply = self.server.post(endpoint, body).await;
        if reply.is_ok() {
            self.store.learn(&harvest(&reply.json, browse_id));
            reply.json = Value::Null;
        }
        reply
    }
    /// Those that aren't known well enough.
    async fn look_up_songs(&self, ids: impl Iterator<Item = &String>) -> Result<(), String> {
        let missing: Vec<_> = ids.filter(|id| self.store.song(id, false).is_none()).collect();
        let mut batches: Vec<_> = missing.chunks(BATCH).rev().collect();
        while let Some(batch) = batches.pop() {
            let known = serious(self.look_up("music/get_queue", json!({ "videoIds": batch }), None).await)?;
            // A single song that is gone has all of them refused, so it is looked for by halves
            if !known && batch.len() > 1 {
                let (first, second) = batch.split_at(batch.len() / 2);
                batches.extend([second, first]);
                sleep(BETWEEN).await;
            }
        }
        Ok(())
    }
    async fn look_up_page(&self, id: &str) -> Reply {
        self.look_up("browse", json!({ "browseId": id }), Some(id)).await
    }

    fn liked(&self, count: usize) -> Playlist {
        Playlist {
            id: LIKED_ID.into(),
            kind: PlaylistKind::Liked,
            title: "Liked Music".into(),
            description: "Songs you like end up here.".into(),
            owner: "Auto playlist".into(),
            count: Some(count),
            cover: drawn(LIKED_ID),
            shared: false,
        }
    }
    /// What the listener has saved.
    async fn saved(&self) -> Facts {
        let mut saved = Facts::default();
        for id in self.store.saved() {
            if self.store.album(&id).is_none() && self.store.playlist(&id).is_none() {
                // Albums can be had as playlists too
                self.look_up_page(&format!("VL{id}")).await;
            }
            if let Some(album) = self.store.album(&id) {
                saved.albums.push(album);
            } else if let Some(playlist) = self.store.playlist(&id) {
                saved.playlists.push(playlist);
            }
        }
        saved
    }
    pub async fn playlists(&self) -> Vec<Playlist> {
        self.with_own(self.saved().await.playlists)
    }
    fn with_own(&self, saved: Vec<Playlist>) -> Vec<Playlist> {
        let mut playlists = vec![self.liked(self.store.liked().len())];
        playlists.extend(self.own_playlists());
        playlists.extend(saved);
        playlists
    }
    fn own_playlists(&self) -> Vec<Playlist> {
        self.store.own_playlists().into_iter().map(|list| self.with_cover(list)).collect()
    }
    /// A server may have one for it.
    fn with_cover(&self, mut own: Playlist) -> Playlist {
        if self.account.is_some()
            && let Some(theirs) = self.store.playlist(&own.id)
        {
            own.cover = theirs.cover;
        }
        own
    }
    async fn collection(&self) -> pages::Collection {
        let mut artists = vec![];
        for id in self.store.subscribed() {
            if self.store.artist(&id).is_none() {
                self.look_up_page(&id).await;
            }
            artists.extend(self.store.artist(&id));
        }
        let saved = self.saved().await;
        let songs = self.songs(&self.store.liked()).await;
        pages::Collection { playlists: self.with_own(saved.playlists), songs, albums: saved.albums, artists }
    }

    /// The songs of a list that is kept here.
    fn listed(&self, playlist_id: &str) -> Option<Vec<String>> {
        if playlist_id == LIKED_ID {
            return Some(self.store.liked());
        }
        self.store.marks().is_own(playlist_id).then(|| self.store.own_playlist_songs(playlist_id))
    }
    fn described(&self, playlist_id: &str, count: usize) -> Option<Playlist> {
        if playlist_id == LIKED_ID {
            Some(self.liked(count))
        } else {
            self.store.own_playlist(playlist_id).map(|list| self.with_cover(list))
        }
    }

    // Pages

    async fn browse(&self, id: &str) -> Option<Reply> {
        let marks = self.store.marks();
        if let Some(id) = id.strip_prefix("VL") {
            let songs = self.songs(&self.listed(id)?).await;
            return Some(Reply::ok(pages::playlist(&marks, &self.described(id, songs.len())?, &songs)));
        }
        if !id.starts_with("FEmusic_li") {
            return None;
        }
        let Some(mut page) = pages::collection(&marks, &self.collection().await, id) else { return Some(Reply::not_found()) };
        if let Some((items, more)) = self.all(id, 0)
            && let Some(body) = page.pointer_mut(&format!("{SECTIONS}/0"))
        {
            *body = json!({ "gridRenderer": {
                "items": items, "itemSize": "COLLECTION_STYLE_ITEM_SIZE_SMALL", "continuations": more,
            } });
        }
        Some(Reply::ok(page))
    }

    async fn options(&self, target: Target<'_>) -> Value {
        let wanted: Vec<String> = match target {
            Target { video_id: Some(id), .. } => vec![id.into()],
            Target { playlist_id: Some(id), .. } => self.listed(id).unwrap_or_default(),
            Target { .. } => vec![],
        };
        let options = self.store.own_playlists().into_iter().map(|playlist| {
            let songs = self.store.own_playlist_songs(&playlist.id);
            let has_all = !wanted.is_empty() && wanted.iter().all(|id| songs.contains(id));
            (playlist, has_all)
        });
        pages::add_to_playlist_options(&options.collect::<Vec<_>>())
    }

    /// Plays a list of the library, or a mix that starts from one.
    async fn next(&self, request: Request<'_>) -> Option<Reply> {
        let id = request.text("playlistId")?;
        if let Some(seed) = id.strip_prefix("RDAMPL").and_then(|list| self.listed(list)) {
            let Some(seed) = seed.choose(&mut rand::rng()) else { return Some(Reply::not_found()) };
            let body = json!({ "videoId": seed, "playlistId": format!("RDAMVM{seed}") });
            return Some(self.upstream_next(body).await);
        }
        let mut ids = self.listed(id)?;
        if request.text("params") == Some(SHUFFLE) {
            ids.shuffle(&mut rand::rng());
        }
        let index = ids.iter().position(|id| Some(id.as_str()) == request.text("videoId")).unwrap_or(0);
        let Some(current) = ids.get(index).cloned() else { return Some(Reply::not_found()) };
        // The server only knows what belongs to the song
        let about = self.upstream_next(json!({ "videoId": current }));
        let (songs, about) = tokio::join!(self.songs(&ids), about);

        let marks = self.store.marks();
        let rows = songs.iter().enumerate().map(|(i, song)| queue_item(&marks, song, id, i, i == index));
        let contents: Vec<_> = rows.chain(songs.last().map(pages::automix)).collect();
        let panel = json!({ "playlistId": id, "isInfinite": false, "contents": contents });
        let mut tabs = vec![pages::queue_tab(&self.described(id, songs.len())?.title, panel, None)];
        let theirs = about.json.pointer(TABS).and_then(Value::as_array);
        match theirs {
            Some(theirs) => tabs.extend(theirs.iter().skip(1).cloned()),
            None => tabs.extend(pages::Tabs::default().build()),
        }
        Some(Reply::ok(pages::page(tabs, &current, id)))
    }
    async fn upstream_next(&self, body: Value) -> Reply {
        let Value::Object(body) = body else { return Reply::not_found() };
        let mut reply = self.server.post("next", body).await;
        if reply.is_ok() {
            self.store.learn(&harvest(&reply.json, None));
            overlay::apply(&mut reply.json, &self.store.marks(), None);
        }
        reply
    }

    /// Adds what only the listener's own history can tell to a page of the server.
    pub async fn complete(&self, browse_id: Option<&str>, answer: &mut Value) {
        let played = self.store.plays(LISTEN_AGAIN);
        if browse_id != Some(HOME) || played.is_empty() {
            return;
        }
        let marks = self.store.marks();
        let songs = self.songs(&played).await;
        let songs = songs.iter().filter(|song| marks.like_status(&song.video_id) != LikeStatus::Dislike);
        let rows: Vec<_> = songs.map(|song| track_row(&marks, song, None, true)).collect();
        if let Some(sections) = answer.pointer_mut(SECTIONS).and_then(Value::as_array_mut)
            && !rows.is_empty()
        {
            sections.insert(0, Carousel { title: "Listen again", contents: rows, per_column: Some(4), ..Carousel::default() }.build());
        }
    }
}
