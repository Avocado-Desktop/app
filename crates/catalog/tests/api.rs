//! What a client relies on, beyond the recordings.

mod support;

use std::collections::{BTreeSet, HashSet};
use std::fs;

use avocado_catalog::{Catalog, Song};
use serde_json::{Value, json};
use support::respond;

const HOME: &str = "FEmusic_home";
const SONG: &str = "1hjkiss1nvf";
const OTHER_SONG: &str = "67fonv1u7kp";
const ALBUM: &str = "OLAK5uy_lobbymusic";
const ARTIST: &str = "UCthenightporters";
const PLAYLIST: &str = "PLinboxzero";

fn found(catalog: &Catalog, endpoint: &str, body: &Value) -> Value {
    respond(catalog, endpoint, body).unwrap_or_else(|| panic!("{endpoint} {body} was not found"))
}

fn browse(catalog: &Catalog, id: &str) -> Value {
    found(catalog, "browse", &json!({ "browseId": id }))
}

fn sections(page: &Value) -> &Value {
    page.pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer").unwrap()
}

fn tabs(next: &Value) -> &Vec<Value> {
    let tabs = "/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs";
    next.pointer(tabs).unwrap().as_array().unwrap()
}

fn queue(next: &Value) -> &Value {
    tabs(next)[0].pointer("/tabRenderer/content/musicQueueRenderer/content/playlistPanelRenderer").unwrap()
}

/// The ids of a queue's songs, without the preview of what plays after them.
fn queued(panel: &Value) -> Vec<&str> {
    let items = panel["contents"].as_array().unwrap().iter();
    items.filter_map(|item| item.pointer("/playlistPanelVideoRenderer/videoId")?.as_str()).collect()
}

#[test]
fn home_pages_through_continuations_without_repeating_a_shelf() {
    let catalog = Catalog::open(None);
    let first = browse(&catalog, HOME);
    let mut page = sections(&first).clone();
    let mut titles = Vec::new();
    let mut requests = 1;
    loop {
        titles.extend(page["contents"].as_array().unwrap().iter().map(|shelf| {
            let header = &shelf["musicCarouselShelfRenderer"]["header"]["musicCarouselShelfBasicHeaderRenderer"];
            header["title"]["runs"][0]["text"].as_str().unwrap().to_owned()
        }));
        let Some(token) = page.pointer("/continuations/0/nextContinuationData/continuation") else { break };
        requests += 1;
        assert!(requests < 10);
        let next = found(&catalog, "browse", &json!({ "continuation": token }));
        page = next["continuationContents"]["sectionListContinuation"].clone();
    }
    assert!(requests > 1);
    assert_eq!(titles.iter().collect::<HashSet<_>>().len(), titles.len());
}

#[test]
fn a_home_chip_filters_the_page_and_offers_a_way_back() {
    let catalog = Catalog::open(None);
    let chip = |page: &Value| sections(page).pointer("/header/chipCloudRenderer/chips/0/chipCloudChipRenderer").unwrap().clone();
    let plain = browse(&catalog, HOME);
    let filtered = found(&catalog, "browse", &chip(&plain)["navigationEndpoint"]["browseEndpoint"]);
    assert_eq!(chip(&filtered)["isSelected"], true);
    assert_eq!(chip(&filtered)["onDeselectedCommand"]["browseEndpoint"]["browseId"], HOME);
    assert_ne!(sections(&filtered)["contents"], sections(&plain)["contents"]);
}

/// Collects the requests that a page's links lead to.
fn links(node: &Value, out: &mut Vec<(&'static str, Value)>) {
    match node {
        Value::Array(items) => items.iter().for_each(|item| links(item, out)),
        Value::Object(fields) => {
            for (key, value) in fields {
                match key.as_str() {
                    "browseEndpoint" => out.push(("browse", json!({ "browseId": value["browseId"], "params": value["params"] }))),
                    "nextContinuationData" => out.push(("browse", json!({ "continuation": value["continuation"] }))),
                    "watchEndpoint" | "watchPlaylistEndpoint" => out.push(("next", value.clone())),
                    "searchEndpoint" => out.push(("search", value.clone())),
                    _ => links(value, out),
                }
            }
        }
        _ => {}
    }
}

#[test]
fn every_link_on_every_page_resolves() {
    let catalog = Catalog::open(None);
    let mut seen = HashSet::new();
    let mut pending = vec![("guide", json!({})), ("browse", json!({ "browseId": HOME }))];
    while let Some((endpoint, body)) = pending.pop() {
        if !seen.insert(format!("{endpoint}{body}")) {
            continue;
        }
        let page = found(&catalog, endpoint, &body);
        if endpoint == "next" {
            // Stations lead to more stations without end, so from a queue only follow its lyrics and related tabs
            tabs(&page)[1..].iter().for_each(|tab| links(tab, &mut pending));
        } else {
            links(&page, &mut pending);
        }
    }
    assert!(seen.len() > 100);
}

#[test]
fn next_selects_the_requested_track_inside_its_playlist() {
    let catalog = Catalog::open(None);
    let whole = found(&catalog, "next", &json!({ "playlistId": PLAYLIST }));
    let wanted = queued(queue(&whole))[2];
    let next = found(&catalog, "next", &json!({ "playlistId": PLAYLIST, "videoId": wanted }));
    let items = queue(&next)["contents"].as_array().unwrap();
    let selected: Vec<_> = items.iter().filter(|item| item["playlistPanelVideoRenderer"]["selected"] == true).collect();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0]["playlistPanelVideoRenderer"]["videoId"], wanted);
}

#[test]
fn a_radio_keeps_going_through_its_continuations() {
    let catalog = Catalog::open(None);
    let first = found(&catalog, "next", &json!({ "videoId": SONG }));
    let mut panel = queue(&first).clone();
    assert_eq!(panel["isInfinite"], true);
    for _ in 0..4 {
        let token = panel.pointer("/continuations/0/nextRadioContinuationData/continuation").unwrap();
        let next = found(&catalog, "next", &json!({ "continuation": token }));
        panel = next["continuationContents"]["playlistPanelContinuation"].clone();
        assert!(queued(&panel).len() > 5);
    }
}

#[test]
fn shuffling_keeps_every_song() {
    let shuffled = json!({ "playlistId": PLAYLIST, "params": "wAEB8gECGAE%3D" });
    let plain = found(&Catalog::open(None), "next", &json!({ "playlistId": PLAYLIST }));
    for random in [|| 0.0, || 0.5, || 0.999_999] {
        let next = found(&Catalog::with_entropy(None, || 0, random), "next", &shuffled);
        assert_eq!(BTreeSet::from_iter(queued(queue(&next))), BTreeSet::from_iter(queued(queue(&plain))));
    }
    let first = Catalog::with_entropy(None, || 0, || 0.0);
    assert_ne!(queued(queue(&found(&first, "next", &shuffled))), queued(queue(&plain)));
}

#[test]
fn liking_saving_and_subscribing_show_up_in_the_library() {
    let catalog = Catalog::open(None);
    found(&catalog, "like/like", &json!({ "target": { "videoId": SONG } }));
    found(&catalog, "like/like", &json!({ "target": { "playlistId": ALBUM } }));
    found(&catalog, "subscription/subscribe", &json!({ "channelIds": [ARTIST] }));
    let landing = browse(&catalog, "FEmusic_library_landing").to_string();
    for name in ["Liked Music", "Lobby Music", "The Night Porters"] {
        assert!(landing.contains(name), "{name}");
    }
    assert!(browse(&catalog, "VLLM").to_string().contains(SONG));
    found(&catalog, "like/removelike", &json!({ "target": { "videoId": SONG } }));
    assert!(!browse(&catalog, "VLLM").to_string().contains(SONG));
    assert_eq!(respond(&catalog, "like/like", &json!({ "target": { "videoId": "nope" } })), None);
}

#[test]
fn a_playlist_can_be_created_filled_renamed_played_and_deleted() {
    let catalog = Catalog::open(None);
    let created = found(&catalog, "playlist/create", &json!({ "title": "Mine", "videoIds": [SONG] }));
    let id = &created["playlistId"];
    let actions = json!([
        { "action": "ACTION_ADD_VIDEO", "addedVideoId": OTHER_SONG },
        { "action": "ACTION_ADD_VIDEO", "addedVideoId": OTHER_SONG },
        { "action": "ACTION_SET_PLAYLIST_NAME", "playlistName": "Renamed" },
        { "action": "ACTION_ADD_VIDEO" },
        null,
    ]);
    found(&catalog, "browse/edit_playlist", &json!({ "playlistId": id, "actions": actions }));
    assert!(found(&catalog, "guide", &json!({})).to_string().contains("Renamed"));
    let next = found(&catalog, "next", &json!({ "playlistId": id }));
    assert_eq!(queued(queue(&next)), [SONG, OTHER_SONG]);
    found(&catalog, "playlist/delete", &json!({ "playlistId": id }));
    let page = json!({ "browseId": format!("VL{}", id.as_str().unwrap()) });
    assert_eq!(respond(&catalog, "browse", &page), None);
    assert_eq!(respond(&catalog, "playlist/create", &json!({ "title": "  " })), None);
    let edit = json!({ "playlistId": PLAYLIST, "actions": [] });
    assert_eq!(respond(&catalog, "browse/edit_playlist", &edit), None);
}

#[test]
fn playlist_ids_are_unique_even_without_chance() {
    let catalog = Catalog::with_entropy(None, || 0, || 0.0);
    let create = || found(&catalog, "playlist/create", &json!({ "title": "Mine" }))["playlistId"].to_string();
    assert_eq!((0..50).map(|_| create()).collect::<HashSet<_>>().len(), 50);
}

#[test]
fn bad_input_is_not_found_and_never_panics() {
    let catalog = Catalog::open(None);
    let junk = [json!(null), json!(7), json!([1, null]), json!({}), json!(""), json!("nope"), json!("%%%"), json!("🥑 Ü İ")];
    let fields = ["browseId", "continuation", "params", "query", "input", "videoId", "playlistId", "videoIds", "channelIds"];
    for endpoint in avocado_catalog::ENDPOINTS {
        for value in &junk {
            for field in fields.iter().chain(&["target", "actions", "title", "serializedSharedEntity"]) {
                respond(&catalog, endpoint, &json!({ *field: value }));
            }
        }
    }
    for token in [
        json!({ "page": "home", "offset": u64::MAX }),
        json!({ "page": "home", "offset": -1, "mood": "none" }),
        json!({ "page": "radio", "seed": format!("RDAMVM{SONG}"), "round": u64::MAX, "filter": "none" }),
        json!({ "page": "radio", "round": "x" }),
    ] {
        let token = json!({ "continuation": avocado_catalog::encode_token(&token) });
        respond(&catalog, "browse", &token);
        respond(&catalog, "next", &token);
    }
    assert_eq!(respond(&catalog, "browse", &json!({ "browseId": "UCnobody" })), None);
    assert_eq!(respond(&catalog, "browse", &json!({ "continuation": "%%%" })), None);
    assert_eq!(respond(&catalog, "nothing", &json!({})), None);
}

#[test]
fn share_links_stay_on_this_site() {
    let catalog = Catalog::open(None);
    let share = |path: &str| {
        let entity = avocado_catalog::encode_token(&json!({ "path": path }));
        respond(&catalog, "share/get_share_panel", &json!({ "serializedSharedEntity": entity }))
    };
    assert!(share("/watch?v=x").unwrap().to_string().contains("http://avocado.test/watch?v=x"));
    assert_eq!(share("//elsewhere.test"), None);
    assert_eq!(share("https://elsewhere.test"), None);
}

#[test]
fn the_library_survives_a_restart() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("data/library.json");
    let catalog = Catalog::open(Some(file.clone()));
    found(&catalog, "like/like", &json!({ "target": { "videoId": SONG } }));
    found(&catalog, "playlist/create", &json!({ "title": "Mine", "videoIds": [SONG] }));
    let guide = found(&catalog, "guide", &json!({}));
    assert_eq!(found(&Catalog::open(Some(file.clone())), "guide", &json!({})), guide);

    let saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(saved["liked"], json!([SONG]));
    assert_eq!(saved["playlists"][0]["videoIds"], json!([SONG]));
    let files: Vec<_> = fs::read_dir(file.parent().unwrap()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(files, ["library.json"]);
}

#[test]
fn an_older_library_without_every_field_is_read() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("library.json");
    fs::write(&file, json!({ "liked": [SONG] }).to_string()).unwrap();
    assert!(browse(&Catalog::open(Some(file)), "VLLM").to_string().contains(SONG));
}

#[test]
fn an_unreadable_library_is_set_aside() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("library.json");
    fs::write(&file, "{ not json").unwrap();
    let catalog = Catalog::open(Some(file.clone()));
    found(&catalog, "like/like", &json!({ "target": { "videoId": SONG } }));
    assert_eq!(fs::read_to_string(folder.path().join("library.json.broken")).unwrap(), "{ not json");
    assert!(fs::read_to_string(&file).unwrap().contains(SONG));
}

/// All bytes from `start` up to `end`, in as many reads as it takes.
fn read(song: &Song, start: usize, end: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    while start + bytes.len() < end {
        let at = start + bytes.len();
        let part = song.read(at as u64, end - at);
        assert!(!part.is_empty() && part.len() <= end - at);
        bytes.extend(part);
    }
    bytes
}

#[test]
fn any_part_of_a_song_matches_the_whole() {
    let song = Catalog::open(None).song(SONG).unwrap();
    let size = song.len() as usize;
    let whole = read(&song, 0, size);
    assert_eq!([&whole[..4], &whole[8..12]], [b"RIFF", b"WAVE"]);
    assert_eq!(whole[40..44], (size as u32 - 44).to_le_bytes());
    assert!(whole[44..].iter().any(|&byte| byte != 0));
    // Odd offsets, inside the header, across several bars, and at the end. Another catalog has nothing cached
    let song = Catalog::open(None).song(SONG).unwrap();
    for (start, end) in [(3, 30), (43, 45), (44, 45), (700_001, 1_500_003), (size - 10, size)] {
        assert_eq!(read(&song, start, end), whole[start..end], "{start}..{end}");
    }
    assert!(song.read(size as u64, 10).is_empty());
    assert!(song.read(u64::MAX, 10).is_empty());
    assert!(song.read(0, 0).is_empty());
}

#[test]
fn songs_can_be_shared_between_threads() {
    let catalog = Catalog::open(None);
    let parts: Vec<_> = std::thread::scope(|scope| {
        let reads: Vec<_> = (0..8).map(|_| scope.spawn(|| catalog.song(SONG).unwrap().read(44, 100_000))).collect();
        reads.into_iter().map(|read| read.join().unwrap()).collect()
    });
    assert!(parts.iter().all(|part| *part == parts[0]));
    assert!(catalog.song("nope").is_none());
}
