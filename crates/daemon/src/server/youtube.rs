use std::{ops::Range, path::PathBuf, sync::Arc};

use avocado_innertube::{
    server::{Answer, Body, File, Reply, Server, Video},
    youtube::YouTube,
};
use bytes::Bytes;
use serde_json::{Value, json};

use crate::{
    components::Components,
    songs::{SongError, Songs},
};

/// YouTube Music. Its songs are found by components.
pub struct YouTubeMusic {
    youtube: YouTube,
    songs: Songs,
}
impl YouTubeMusic {
    /// `folder`: for songs while they are downloaded.
    pub fn new(components: Components, folder: PathBuf) -> Self {
        Self { youtube: YouTube::new(), songs: Songs::new(components, None, folder) }
    }
    /// As somebody who has an account there.
    pub fn signed_in(components: Components, youtube: YouTube, folder: PathBuf) -> Self {
        Self { songs: Songs::new(components, Some(youtube.clone()), folder), youtube }
    }
    pub fn youtube(&self) -> &YouTube {
        &self.youtube
    }
    async fn player(&self, video_id: &str) -> Reply {
        if !is_video_id(video_id) {
            return Reply::failure(400, "Not a video id.", "INVALID_ARGUMENT");
        }
        match self.songs.get(video_id).await {
            Ok(song) => Reply::ok(song.player_response.clone()),
            Err(SongError::Refused(reason)) => Reply::ok(json!({ "playabilityStatus": { "status": "UNPLAYABLE", "reason": reason } })),
            Err(SongError::NotFound(reason)) => Reply::failure(502, &reason, "UNAVAILABLE"),
        }
    }
}
impl Server for YouTubeMusic {
    fn id(&self) -> &str {
        "youtube"
    }
    fn origin(&self) -> &str {
        "https://music.youtube.com"
    }
    fn post<'a>(&'a self, endpoint: &'a str, body: Body) -> Answer<'a, Reply> {
        Box::pin(async move {
            if endpoint == "player" {
                self.player(body.get("videoId").and_then(Value::as_str).unwrap_or_default()).await
            } else {
                self.youtube.forward(endpoint, body).await
            }
        })
    }
    fn file<'a>(&'a self, video_id: &'a str) -> Answer<'a, Option<Arc<dyn File>>> {
        Box::pin(async move {
            let song = if is_video_id(video_id) { self.songs.get(video_id).await.ok()? } else { return None };
            Some(song as Arc<dyn File>)
        })
    }
    fn video<'a>(&'a self, video_id: &'a str) -> Answer<'a, Option<Video>> {
        Box::pin(self.songs.video(video_id))
    }
    fn read_video<'a>(&'a self, video_id: &'a str, part: Range<u64>) -> Answer<'a, Option<Bytes>> {
        Box::pin(async move { if is_video_id(video_id) { self.songs.read_video(video_id, part).await } else { None } })
    }
    fn prepare<'a>(&'a self, video_id: &'a str) -> Answer<'a, ()> {
        Box::pin(async move {
            if is_video_id(video_id) {
                // If it fails, it is asked for again when its turn comes
                let _ = self.songs.get(video_id).await;
            }
        })
    }
}
fn is_video_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
