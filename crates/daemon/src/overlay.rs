//! A server that nobody is signed in to answers as if nothing were liked, and with prompts to sign in. For a library that is kept
//! here, its answers get the listener's own marks, and buttons that work.
use std::collections::HashSet;

use avocado_library::{
    LikeStatus, Marks,
    build::menus::{like_button, like_item, save_item, save_toggle, subscribe_endpoints, subscribe_item},
};
use serde_json::{Value, json};

use crate::harvest::{played_list, queued_list};

/// `browse_id`: of the page that the answer is, if it is one.
pub fn apply(answer: &mut Value, marks: &Marks, browse_id: Option<&str>) {
    let page = Page {
        marks,
        artist: browse_id.filter(|id| id.starts_with("UC")),
        playlist: browse_id.and_then(|id| id.strip_prefix("VL")),
        // Of their own pages, songs are only listed, not suggested
        suggests: !browse_id.is_some_and(|id| ["UC", "MPREb", "VL"].iter().any(|prefix| id.starts_with(prefix))),
    };
    page.walk(answer);
}

/// Takes out what a server of one's own can't do: links for others, and other people's playlists as a part of the library.
pub fn leave_out(answer: &mut Value) {
    match answer {
        Value::Array(items) => {
            items.retain(|item| !cannot_be_done(item));
            items.iter_mut().for_each(leave_out);
        }
        Value::Object(fields) => fields.values_mut().for_each(leave_out),
        _ => {}
    }
}
fn cannot_be_done(item: &Value) -> bool {
    if let Some(link) = item.get("menuNavigationItemRenderer") {
        return link.pointer("/navigationEndpoint/shareEntityEndpoint").is_some();
    }
    let toggle = item.get("toggleButtonRenderer").or_else(|| item.get("toggleMenuServiceItemRenderer"));
    let list = toggle.and_then(|toggle| text(toggle, "/defaultServiceEndpoint/likeEndpoint/target/playlistId"));
    list.is_some_and(|id| id.starts_with("PL"))
}

/// Takes out playlists that were deleted. YouTube may go on listing them for a while.
pub fn without_playlists(answer: &mut Value, deleted: &HashSet<String>) {
    match answer {
        Value::Array(items) => {
            items.retain(|item| !playlist_of(item).is_some_and(|id| deleted.contains(id)));
            items.iter_mut().for_each(|item| without_playlists(item, deleted));
        }
        Value::Object(fields) => fields.values_mut().for_each(|value| without_playlists(value, deleted)),
        _ => {}
    }
}
/// The playlist that an entry of a list stands for.
fn playlist_of(item: &Value) -> Option<&str> {
    if let Some(option) = item.get("playlistAddToOptionRenderer") {
        return option.get("playlistId")?.as_str();
    }
    let places = ["/navigationEndpoint/browseEndpoint/browseId", "/title/runs/0/navigationEndpoint/browseEndpoint/browseId"];
    let kinds = ["guideEntryRenderer", "musicTwoRowItemRenderer", "musicResponsiveListItemRenderer"];
    let entry = kinds.iter().find_map(|kind| item.get(kind))?;
    places.iter().find_map(|place| entry.pointer(place)?.as_str()?.strip_prefix("VL"))
}

struct Page<'a> {
    marks: &'a Marks,
    artist: Option<&'a str>,
    playlist: Option<&'a str>,
    suggests: bool,
}

/// What a menu is about.
#[derive(Default)]
struct Target {
    video_id: Option<String>,
    playlist_id: Option<String>,
    artist_id: Option<String>,
}

fn icon<'a>(node: &'a Value, field: &str) -> &'a str {
    node.get(field).and_then(|icon| icon.get("iconType")).and_then(Value::as_str).unwrap_or_default()
}
fn text(node: &Value, pointer: &str) -> Option<String> {
    node.pointer(pointer)?.as_str().map(Into::into)
}
/// Leads to a prompt, or reports something about the account.
fn needs_account(endpoint: Option<&Value>) -> bool {
    endpoint.is_some_and(|endpoint| ["modalEndpoint", "feedbackEndpoint", "signInEndpoint"].iter().any(|name| endpoint.get(name).is_some()))
}
fn video_of(node: &Value) -> Option<String> {
    let places = ["/videoId", "/playlistItemData/videoId", "/navigationEndpoint/watchEndpoint/videoId", "/onTap/watchEndpoint/videoId"];
    places.iter().find_map(|place| text(node, place))
}
fn artist_of(node: &Value) -> Option<String> {
    let places = ["/navigationEndpoint/browseEndpoint/browseId", "/onTap/browseEndpoint/browseId"];
    places.iter().find_map(|place| text(node, place)).filter(|id| id.starts_with("UC"))
}

impl Page<'_> {
    fn walk(&self, node: &mut Value) {
        match node {
            Value::Array(items) => items.iter_mut().for_each(|item| self.walk(item)),
            Value::Object(fields) => {
                for (name, value) in fields.iter_mut() {
                    self.change(name, value);
                    self.walk(value);
                }
            }
            _ => {}
        }
    }

    fn change(&self, name: &str, node: &mut Value) {
        match name {
            "likeButtonRenderer" => {
                if let Some(id) = text(node, "/target/videoId") {
                    *node = like_button(self.marks, &id)["likeButtonRenderer"].take();
                }
            }
            "subscribeButtonRenderer" => {
                let Some(id) = self.artist.map(Into::into).or_else(|| text(node, "/channelId")) else { return };
                let Some(button) = node.as_object_mut() else { return };
                button.shift_remove("signInEndpoint");
                button.insert("channelId".into(), id.as_str().into());
                button.insert("subscribed".into(), self.marks.is_subscribed(&id).into());
                button.insert("serviceEndpoints".into(), subscribe_endpoints(&id).to_vec().into());
            }
            // The queue as a playlist
            "chipCloudChipRenderer" if icon(node, "icon") == "ADD_TO_PLAYLIST" && needs_account(node.get("navigationEndpoint")) => {
                node["navigationEndpoint"] = json!({ "saveQueueToPlaylistCommand": {} });
            }
            "musicResponsiveHeaderRenderer" => self.header(node),
            "musicCarouselShelfRenderer" if self.suggests => self.hide(node),
            // Only a radio is without end
            "playlistPanelRenderer" if node["isInfinite"] == true => self.hide(node),
            "playlistPanelContinuation" if node.pointer("/continuations/0/nextRadioContinuationData").is_some() => self.hide(node),
            _ => {}
        }
        if node.pointer("/menu/menuRenderer").is_some() {
            let target = Target {
                video_id: video_of(node),
                playlist_id: queued_list(node),
                artist_id: artist_of(node).or_else(|| self.artist.map(Into::into)),
            };
            if let Some(buttons) = node.get_mut("buttons") {
                self.buttons(buttons, &target);
            }
            self.menu(&mut node["menu"]["menuRenderer"], &target);
        }
    }

    /// The header of a playlist or album.
    fn header(&self, header: &mut Value) {
        let playlist_id = self.playlist.or_else(|| played_list(header)).map(Into::into);
        let target = Target { playlist_id, ..Target::default() };
        if let Some(buttons) = header.get_mut("buttons") {
            self.buttons(buttons, &target);
        }
    }

    /// Those beside a title.
    fn buttons(&self, buttons: &mut Value, target: &Target) {
        let Some(buttons) = buttons.as_array_mut() else { return };
        buttons.retain_mut(|button| {
            if let Some(menu) = button.get_mut("menuRenderer") {
                self.menu(menu, target);
            } else if let Some(toggle) = button.get("toggleButtonRenderer") {
                if icon(toggle, "defaultIcon") == "BOOKMARK_BORDER" {
                    let Some(id) = &target.playlist_id else { return false };
                    *button = save_toggle(self.marks, id);
                }
            } else if let Some(plain) = button.get_mut("buttonRenderer")
                && needs_account(plain.get("navigationEndpoint").or_else(|| plain.get("command")))
            {
                let add = add_to_playlist(target).filter(|_| icon(plain, "icon") == "ADD_TO_PLAYLIST");
                let Some(add) = add else { return false };
                plain["navigationEndpoint"] = add;
            }
            true
        });
    }

    fn menu(&self, menu: &mut Value, target: &Target) {
        let Some(items) = menu.get_mut("items").and_then(Value::as_array_mut) else { return };
        let mut can_be_rated = false;
        items.retain_mut(|item| {
            if let Some(toggle) = item.get("toggleMenuServiceItemRenderer") {
                can_be_rated |= icon(toggle, "defaultIcon").ends_with("FAVORITE");
                let ours = match icon(toggle, "defaultIcon") {
                    "FAVORITE" | "UNFAVORITE" => target.video_id.as_ref().map(|id| like_item(self.marks, id)),
                    "BOOKMARK_BORDER" | "BOOKMARK" => target.playlist_id.as_ref().map(|id| save_item(self.marks, id)),
                    "SUBSCRIBE" => target.artist_id.as_ref().map(|id| subscribe_item(self.marks, id)),
                    _ => return !needs_account(toggle.get("defaultServiceEndpoint")),
                };
                let Some(ours) = ours else { return false };
                *item = ours;
            } else if let Some(link) = item.get_mut("menuNavigationItemRenderer") {
                if icon(link, "icon") == "ADD_TO_PLAYLIST" {
                    let Some(add) = add_to_playlist(target) else { return false };
                    link["navigationEndpoint"] = add;
                }
                return !needs_account(link.get("navigationEndpoint"));
            } else if let Some(service) = item.get("menuServiceItemRenderer") {
                // Somebody else's playlist can't be edited
                return icon(service, "icon") != "REMOVE_FROM_PLAYLIST" && !needs_account(service.get("serviceEndpoint"));
            }
            true
        });
        // Without an account, most rows come without this. The entry in the menu can't tell that a song is disliked.
        if let Some(id) = target.video_id.as_ref().filter(|_| can_be_rated && menu.get("topLevelButtons").is_none()) {
            menu["topLevelButtons"] = json!([like_button(self.marks, id)]);
        }
    }

    /// Takes out songs that the listener doesn't like, but not the one that was asked for.
    fn hide(&self, list: &mut Value) {
        let Some(contents) = list.get_mut("contents").and_then(Value::as_array_mut) else { return };
        contents.retain(|item| {
            let Some(item) = item.as_object().and_then(|item| item.values().next()) else { return true };
            let disliked = |id: String| self.marks.like_status(&id) == LikeStatus::Dislike;
            item["selected"] == true || !video_of(item).is_some_and(disliked)
        });
    }
}

fn add_to_playlist(target: &Target) -> Option<Value> {
    let about = match target {
        Target { video_id: Some(id), .. } => json!({ "videoId": id }),
        Target { playlist_id: Some(id), .. } => json!({ "playlistId": id }),
        Target { .. } => return None,
    };
    Some(json!({ "addToPlaylistEndpoint": about }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt() -> Value {
        json!({ "modalEndpoint": { "modal": { "modalWithTitleAndButtonRenderer": { "button": { "signInEndpoint": { "hack": true } } } } } })
    }
    fn toggle(icon: &str) -> Value {
        json!({ "toggleMenuServiceItemRenderer": { "defaultIcon": { "iconType": icon }, "defaultServiceEndpoint": prompt() } })
    }
    fn link(icon: &str, endpoint: Value) -> Value {
        json!({ "menuNavigationItemRenderer": { "icon": { "iconType": icon }, "navigationEndpoint": endpoint } })
    }
    fn service(icon: &str, endpoint: Value) -> Value {
        json!({ "menuServiceItemRenderer": { "icon": { "iconType": icon }, "serviceEndpoint": endpoint } })
    }
    fn like(id: &str) -> Value {
        json!({ "likeButtonRenderer": {
            "target": { "videoId": id }, "likeStatus": "INDIFFERENT", "likeCommand": prompt(), "dislikeNavigationEndpoint": prompt(),
        } })
    }
    fn song(id: &str) -> Value {
        json!({ "playlistPanelVideoRenderer": { "videoId": id, "menu": { "menuRenderer": {
            "topLevelButtons": [like(id)],
            "items": [
                toggle("FAVORITE"),
                link("ADD_TO_PLAYLIST", prompt()),
                link("SHARE", json!({ "shareEntityEndpoint": {} })),
                service("REMOVE_FROM_PLAYLIST", json!({ "playlistEditEndpoint": {} })),
                service("FLAG", prompt()),
            ],
        } } } })
    }
    fn marks() -> Marks {
        let texts = |ids: &[&str]| ids.iter().map(|&id| id.into()).collect();
        Marks {
            ratings: [("liked".into(), true), ("disliked".into(), false)].into(),
            saved: texts(&["PLsaved"]),
            subscribed: texts(&["UCartist"]),
            ..Marks::default()
        }
    }
    #[test]
    fn a_song_without_a_rating_gets_one() {
        let mut row = song("disliked");
        row["playlistPanelVideoRenderer"]["menu"]["menuRenderer"].as_object_mut().unwrap().shift_remove("topLevelButtons");
        apply(&mut row, &marks(), None);
        let button = row.pointer("/playlistPanelVideoRenderer/menu/menuRenderer/topLevelButtons/0/likeButtonRenderer").unwrap();
        assert_eq!((&button["likeStatus"], &button["target"]["videoId"]), (&"DISLIKE".into(), &"disliked".into()));
    }

    fn asks_to_sign_in(answer: &Value) -> bool {
        answer.to_string().contains("signInEndpoint")
    }

    #[test]
    fn songs_get_the_listeners_rating_and_buttons_that_work() {
        let mut answer = json!({ "contents": [song("liked"), song("other")] });
        apply(&mut answer, &marks(), None);
        assert!(!asks_to_sign_in(&answer), "{answer}");
        let menu = |i: usize| answer["contents"][i].pointer("/playlistPanelVideoRenderer/menu/menuRenderer").unwrap();
        assert_eq!(menu(0)["topLevelButtons"][0]["likeButtonRenderer"]["likeStatus"], "LIKE");
        assert_eq!(menu(1)["topLevelButtons"][0]["likeButtonRenderer"]["likeStatus"], "INDIFFERENT");
        assert_eq!(menu(0)["items"][0]["toggleMenuServiceItemRenderer"]["isToggled"], true);
        let add = &menu(0)["items"][1]["menuNavigationItemRenderer"]["navigationEndpoint"];
        assert_eq!(*add, json!({ "addToPlaylistEndpoint": { "videoId": "liked" } }));
        // Sharing stays; removing it from somebody's playlist and reporting it don't
        assert_eq!(menu(0)["items"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn playlists_and_artists_can_be_added_to_the_library() {
        let queue = |id: &str| service("QUEUE_PLAY_NEXT", json!({ "queueAddEndpoint": { "queueTarget": { "playlistId": id } } }));
        let card = |id: &str| json!({ "musicTwoRowItemRenderer": { "menu": { "menuRenderer": { "items": [queue(id), toggle("BOOKMARK_BORDER"), link("ADD_TO_PLAYLIST", prompt())] } } } });
        let artist = json!({ "musicTwoRowItemRenderer": {
            "navigationEndpoint": { "browseEndpoint": { "browseId": "UCartist" } }, "menu": { "menuRenderer": { "items": [toggle("SUBSCRIBE")] } },
        } });
        // Of a podcast, which has no list of songs
        let other = json!({ "musicTwoRowItemRenderer": { "menu": { "menuRenderer": { "items": [toggle("BOOKMARK_BORDER")] } } } });
        let mut answer = json!([card("PLsaved"), card("PLother"), artist, other]);
        apply(&mut answer, &marks(), Some("FEmusic_home"));
        assert!(!asks_to_sign_in(&answer), "{answer}");
        let items = |i: usize| answer[i].pointer("/musicTwoRowItemRenderer/menu/menuRenderer/items").unwrap();
        let toggled = |i: usize, item: usize| items(i)[item]["toggleMenuServiceItemRenderer"]["isToggled"] == true;
        assert!(toggled(0, 1) && !toggled(1, 1) && toggled(2, 0));
        assert_eq!(items(3), &json!([]));
    }

    #[test]
    fn headers_get_working_buttons() {
        let mut answer = json!({ "musicResponsiveHeaderRenderer": { "buttons": [
            { "toggleButtonRenderer": { "defaultIcon": { "iconType": "BOOKMARK_BORDER" }, "defaultNavigationEndpoint": prompt() } },
            { "musicPlayButtonRenderer": { "playNavigationEndpoint": { "watchPlaylistEndpoint": { "playlistId": "PLsaved" } } } },
            { "menuRenderer": { "items": [toggle("BOOKMARK_BORDER"), link("ADD_TO_PLAYLIST", prompt())] } },
        ] } });
        apply(&mut answer, &marks(), Some("MPREb_1"));
        assert!(!asks_to_sign_in(&answer), "{answer}");
        assert_eq!(answer.pointer("/musicResponsiveHeaderRenderer/buttons/0/toggleButtonRenderer/isToggled"), Some(&true.into()));

        // The button knows the artist by another id than the page
        let mut answer = json!({ "subscribeButtonRenderer": { "channelId": "UCother", "subscribed": false, "signInEndpoint": prompt() } });
        apply(&mut answer, &marks(), Some("UCartist"));
        assert!(!asks_to_sign_in(&answer), "{answer}");
        assert_eq!(answer["subscribeButtonRenderer"]["subscribed"], true);
        assert_eq!(answer["subscribeButtonRenderer"]["serviceEndpoints"][1]["unsubscribeEndpoint"]["channelIds"][0], "UCartist");
    }

    #[test]
    fn disliked_songs_are_not_suggested_but_still_listed() {
        let ids = |list: &Value| {
            let rows = list["contents"].as_array().unwrap().iter();
            rows.map(|row| row["playlistPanelVideoRenderer"]["videoId"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
        };
        let songs = || json!([song("liked"), song("disliked")]);
        let mut answer = json!([
            { "playlistPanelRenderer": { "isInfinite": true, "contents": songs() } },
            { "playlistPanelRenderer": { "contents": songs() } },
            { "musicCarouselShelfRenderer": { "contents": songs() } },
        ]);
        apply(&mut answer, &marks(), None);
        assert_eq!(ids(&answer[0]["playlistPanelRenderer"]), ["liked"]);
        assert_eq!(ids(&answer[1]["playlistPanelRenderer"]), ["liked", "disliked"]);
        assert_eq!(ids(&answer[2]["musicCarouselShelfRenderer"]), ["liked"]);

        let mut asked_for = song("disliked");
        asked_for["playlistPanelVideoRenderer"]["selected"] = true.into();
        let mut answer = json!({ "playlistPanelRenderer": { "isInfinite": true, "contents": [asked_for] } });
        apply(&mut answer, &marks(), None);
        assert_eq!(ids(&answer["playlistPanelRenderer"]), ["disliked"]);
    }

    #[test]
    fn what_is_unknown_stays_as_it_is() {
        let answer = json!({ "somethingNewRenderer": { "a": [1, { "b": null }], "menu": "none" }, "text": "x" });
        let mut changed = answer.clone();
        apply(&mut changed, &marks(), None);
        assert_eq!(changed, answer);
    }
}
