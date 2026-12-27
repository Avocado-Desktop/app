//! The library of a listener who has no account on the server: it is kept here, and its pages are made here.
use std::{collections::HashSet, sync::Arc, time::Duration};

use avocado_innertube::server::{Body, Reply, Server};
use avocado_library::{
    LIKED_ID, LikeStatus, Playlist, PlaylistKind, Request, Song, Target,
    build::{
        atoms::SHUFFLE,
        containers::Carousel,
        items::{queue_item, track_row},
    },
    drawn, pages,
};
use rand::seq::{IndexedRandom, SliceRandom};
use serde_json::{Value, json};
use tokio::time::sleep;

use crate::{
    harvest::harvest,
    overlay,
    store::{Facts, Store},
    tasks::Item,
};

const TABS: &str = "/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs";
const HOME: &str = "FEmusic_home";
/// The most that the server is asked about at once.
const BATCH: usize = 50;
/// Of many requests in a row.
const BETWEEN: Duration = Duration::from_millis(100);
/// On the home page.
const LISTEN_AGAIN: usize = 20;

pub struct Local {
    server: Arc<dyn Server>,
    store: Arc<Store>,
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
    pub fn new(server: Arc<dyn Server>, store: Arc<Store>) -> Self {
        Self { server, store }
    }

    /// None if the server has to be asked.
    pub async fn answer(&self, endpoint: &str, body: &Body) -> Option<Reply> {
        let request = Request(body);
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
        playlists.extend(self.store.own_playlists());
        playlists.extend(saved);
        playlists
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
        if playlist_id == LIKED_ID { Some(self.liked(count)) } else { self.store.own_playlist(playlist_id) }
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
        Some(pages::collection(&marks, &self.collection().await, id).map_or_else(Reply::not_found, Reply::ok))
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
        let sections = "/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents";
        if let Some(sections) = answer.pointer_mut(sections).and_then(Value::as_array_mut)
            && !rows.is_empty()
        {
            sections.insert(0, Carousel { title: "Listen again", contents: rows, per_column: Some(4), ..Carousel::default() }.build());
        }
    }
}
