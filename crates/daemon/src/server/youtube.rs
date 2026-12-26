use std::{io, sync::Arc};

use avocado_innertube::{
    server::{Answer, Body, File, Reply, Server},
    youtube::YouTube,
};
use bytes::Bytes;
use serde_json::{Value, json};

use crate::{
    components::Components,
    songs::{Song, SongError, Songs},
};

/// YouTube Music, signed out. Its songs are found by components.
pub struct YouTubeMusic {
    youtube: YouTube,
    songs: Songs,
}
impl YouTubeMusic {
    pub fn new(components: Components) -> Self {
        Self { youtube: YouTube::new(), songs: Songs::new(components) }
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
    fn prepare<'a>(&'a self, video_id: &'a str) -> Answer<'a, ()> {
        Box::pin(async move {
            if is_video_id(video_id) {
                // If it fails, it is asked for again when its turn comes
                let _ = self.songs.get(video_id).await;
            }
        })
    }
}
impl File for Song {
    fn len(&self) -> u64 {
        self.audio.len()
    }
    fn mime_type(&self) -> &str {
        &self.mime_type
    }
    fn read(&self, at: u64, count: usize) -> io::Result<Bytes> {
        self.audio.read(at, count)
    }
}

fn is_video_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
