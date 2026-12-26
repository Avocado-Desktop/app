//! The player page, in parts: servers differ in what stands beside the queue.
use serde_json::{Value, json};

use crate::build::With;
use crate::build::atoms::{browse, icon, text, watch, watch_playlist};
use crate::build::items::{queue_item, radio_id};
use crate::{Marks, Song};

/// Saves the whole queue as a playlist.
pub fn save_chip() -> Value {
    json!({ "chipCloudChipRenderer": {
        "text": text("Save"),
        "icon": icon("ADD_TO_PLAYLIST"),
        "navigationEndpoint": { "saveQueueToPlaylistCommand": {} },
    } })
}

/// What follows a queue that ends: a radio of its last song.
pub fn automix(last: &Song) -> Value {
    let automix = json!({ "automixPlaylistVideoRenderer": {
        "navigationEndpoint": watch_playlist(&radio_id(&last.video_id)),
        "automixMode": "AUTOMIX_MODE_DEFAULT_ON",
    } });
    json!({ "automixPreviewVideoRenderer": { "content": automix } })
}

/// `panel` is a `playlistPanelRenderer`, `chips` a `chipCloudRenderer`.
pub fn queue_tab(title: &str, panel: Value, chips: Option<Value>) -> Value {
    let queue = json!({ "header": { "musicQueueHeaderRenderer": {
        "title": text("Playing from"), "subtitle": text(title), "buttons": [save_chip()],
    } } })
    .with("subHeaderChipCloud", chips)
    .with("content", Some(json!({ "playlistPanelRenderer": panel })));
    json!({ "tabRenderer": { "title": "Up next", "selected": true, "content": { "musicQueueRenderer": queue } } })
}

/// Pages about the current song, by their ids.
#[derive(Debug, Clone, Default)]
pub struct Tabs {
    pub lyrics: Option<String>,
    pub related: Option<String>,
}
impl Tabs {
    pub fn build(self) -> [Value; 2] {
        let tab = |title: &str, id: Option<String>| {
            let tab = json!({ "title": title })
                .with("unselectable", id.is_none().then_some(true.into()))
                .with("endpoint", id.map(|id| browse(&id)));
            json!({ "tabRenderer": tab })
        };
        [tab("Lyrics", self.lyrics), tab("Related", self.related)]
    }
}

/// `tabs`: the queue first.
pub fn page(tabs: Vec<Value>, video_id: &str, playlist_id: &str) -> Value {
    json!({
        "contents": { "singleColumnMusicWatchNextResultsRenderer": { "tabbedRenderer": {
            "watchNextTabbedResultsRenderer": { "tabs": tabs },
        } } },
        "currentVideoEndpoint": watch(video_id, Some(playlist_id)),
    })
}

/// Queue rows for “Play next” and “Add to queue”.
pub fn queue_datas(marks: &Marks, songs: &[Song], playlist_id: Option<&str>) -> Value {
    let row = |(i, song): (usize, &Song)| {
        let id = playlist_id.map_or_else(|| radio_id(&song.video_id), str::to_owned);
        json!({ "content": queue_item(marks, song, &id, i, false) })
    };
    json!({ "queueDatas": songs.iter().enumerate().map(row).collect::<Vec<_>>() })
}
