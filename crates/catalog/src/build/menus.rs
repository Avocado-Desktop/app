use serde_json::{Value, json};

use super::With;
use super::atoms::{browse, icon, label, shuffle_playlist, text, watch, watch_playlist};
use crate::library::{LIKED_ID, Library, LikeStatus};
use crate::seed::{Album, Artist, Playlist, Track};
use crate::token::encode_token;

fn nav(title: &str, icon_type: &str, endpoint: Value) -> Value {
    json!({ "menuNavigationItemRenderer": {
        "text": text(title), "icon": icon(icon_type), "navigationEndpoint": endpoint,
    } })
}

fn service(title: &str, icon_type: &str, endpoint: Value) -> Value {
    json!({ "menuServiceItemRenderer": { "text": text(title), "icon": icon(icon_type), "serviceEndpoint": endpoint } })
}

fn share(path: &str) -> Value {
    let entity = encode_token(&json!({ "path": path }));
    nav("Share", "SHARE", json!({ "shareEntityEndpoint": { "serializedShareEntity": entity } }))
}

/// `target` is `{ videoId }` or `{ playlistId }`, here and below.
fn enqueue(target: &Value) -> [Value; 2] {
    let add = |position: &str| json!({ "queueAddEndpoint": { "queueTarget": target, "queueInsertPosition": position } });
    [
        service("Play next", "QUEUE_PLAY_NEXT", add("INSERT_AFTER_CURRENT_VIDEO")),
        service("Add to queue", "ADD_TO_REMOTE_QUEUE", add("INSERT_AT_END")),
    ]
}

fn like(target: &Value, status: LikeStatus) -> Value {
    json!({ "likeEndpoint": { "status": status.as_str(), "target": target } })
}

/// A menu item for something that is in a collection or not. Texts and icons are for adding, then for removing.
fn like_toggle(texts: [&str; 2], icons: [&str; 2], target: &Value, toggled: bool) -> Value {
    json!({ "toggleMenuServiceItemRenderer": {
        "defaultText": text(texts[0]),
        "defaultIcon": icon(icons[0]),
        "defaultServiceEndpoint": like(target, LikeStatus::Like),
        "toggledText": text(texts[1]),
        "toggledIcon": icon(icons[1]),
        "toggledServiceEndpoint": like(target, LikeStatus::Indifferent),
        "isToggled": toggled,
    } })
}

fn menu(items: Vec<Value>, top_level_buttons: Option<Value>) -> Value {
    let menu = json!({ "items": items }).with("topLevelButtons", top_level_buttons).with("accessibility", Some(label("Action menu")));
    json!({ "menuRenderer": menu })
}

fn like_button(library: &Library, video_id: &str) -> Value {
    let target = json!({ "videoId": video_id });
    json!({ "likeButtonRenderer": {
        "likeStatus": library.like_status(video_id).as_str(),
        "serviceEndpoints": LikeStatus::ALL.map(|status| like(&target, status)),
        "target": target,
    } })
}

/// `in_queue` adds removal from the queue, `playlist_id` removal from that playlist when it's the listener's own.
pub fn track_menu(library: &Library, track: &Track, in_queue: bool, playlist_id: Option<&str>) -> Value {
    let id = track.video_id.as_str();
    let target = json!({ "videoId": id });
    let liked = library.like_status(id) == LikeStatus::Like;
    let mut items = vec![nav("Start mix", "MIX", watch(id, Some(&format!("RDAMVM{id}"))))];
    items.extend(enqueue(&target));
    let texts = ["Add to liked songs", "Remove from liked songs"];
    items.push(like_toggle(texts, ["FAVORITE", "UNFAVORITE"], &target, liked));
    items.push(nav("Save to playlist", "ADD_TO_PLAYLIST", json!({ "addToPlaylistEndpoint": target })));
    if let Some(playlist_id) = playlist_id.filter(|id| library.is_own(id)) {
        let edit = json!({ "playlistEditEndpoint": {
            "playlistId": playlist_id, "actions": [{ "action": "ACTION_REMOVE_VIDEO", "removedVideoId": id }],
        } });
        items.push(service("Remove from playlist", "REMOVE_FROM_PLAYLIST", edit));
    }
    if in_queue {
        items.push(service("Remove from queue", "REMOVE", json!({ "removeFromQueueEndpoint": target })));
    }
    items.push(nav("Go to album", "ALBUM", browse(&track.album.id)));
    items.push(nav("Go to artist", "ARTIST", browse(&track.artist.id)));
    items.push(share(&format!("/watch?v={id}")));
    menu(items, Some(json!([like_button(library, id)])))
}

fn save_item(library: &Library, playlist_id: &str) -> Value {
    let target = json!({ "playlistId": playlist_id });
    let texts = ["Save to library", "Remove from library"];
    like_toggle(texts, ["BOOKMARK_BORDER", "BOOKMARK"], &target, library.is_saved(playlist_id))
}

pub fn playlist_menu(library: &Library, playlist: &Playlist) -> Value {
    let id = playlist.id.as_str();
    let mut items = Vec::new();
    if !playlist.tracks.is_empty() {
        items.push(nav("Shuffle play", "MUSIC_SHUFFLE", shuffle_playlist(id)));
        items.push(nav("Start mix", "MIX", watch_playlist(&format!("RDAMPL{id}"))));
        items.extend(enqueue(&json!({ "playlistId": id })));
    }
    if library.is_own(id) {
        items.push(nav("Edit playlist", "EDIT", json!({ "playlistEditorEndpoint": { "playlistId": id } })));
        items.push(nav("Delete playlist", "DELETE", json!({ "deletePlaylistEndpoint": { "playlistId": id } })));
    } else if id != LIKED_ID {
        items.push(save_item(library, id));
    }
    items.push(share(&format!("/playlist?list={id}")));
    menu(items, None)
}

pub fn album_menu(library: &Library, album: &Album) -> Value {
    let id = album.playlist_id.as_str();
    let target = json!({ "playlistId": id });
    let [play_next, add_to_queue] = enqueue(&target);
    let items = vec![
        nav("Shuffle play", "MUSIC_SHUFFLE", shuffle_playlist(id)),
        nav("Start mix", "MIX", watch_playlist(&format!("RDAMPL{id}"))),
        play_next,
        add_to_queue,
        save_item(library, id),
        nav("Save to playlist", "ADD_TO_PLAYLIST", json!({ "addToPlaylistEndpoint": target })),
        nav("Go to artist", "ARTIST", browse(&album.artist.id)),
        share(&format!("/browse/{}", album.id)),
    ];
    menu(items, None)
}

pub fn artist_menu(artist: &Artist) -> Value {
    let id = &artist.id;
    let items = vec![
        nav("Shuffle play", "MUSIC_SHUFFLE", shuffle_playlist(&format!("RDAO{id}"))),
        nav("Start mix", "MIX", watch_playlist(&format!("RDEM{id}"))),
        share(&format!("/browse/{id}")),
    ];
    menu(items, None)
}

pub fn save_toggle(library: &Library, playlist_id: &str) -> Value {
    let target = json!({ "playlistId": playlist_id });
    json!({ "toggleButtonRenderer": {
        "isToggled": library.is_saved(playlist_id),
        "defaultIcon": icon("BOOKMARK_BORDER"),
        "toggledIcon": icon("BOOKMARK"),
        "defaultServiceEndpoint": like(&target, LikeStatus::Like),
        "toggledServiceEndpoint": like(&target, LikeStatus::Indifferent),
    } })
}
