//! Every response we know of is understood: nothing unknown, nothing of an unexpected shape.
use std::{collections::BTreeSet, fs, io::Read, path::Path};

use avocado_innertube::*;
use serde::Deserialize;
use serde_json::Value;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn problems(endpoint: &str, json: Value) -> Vec<String> {
    match endpoint {
        "guide" => drop(GuideResponse::deserialize(json).unwrap()),
        "browse" | "search" => drop(PageResponse::deserialize(json).unwrap()),
        "next" => drop(NextResponse::deserialize(json).unwrap()),
        "player" => drop(PlayerResponse::deserialize(json).unwrap()),
        "music/get_search_suggestions" => drop(SuggestionsResponse::deserialize(json).unwrap()),
        "playlist/get_add_to_playlist" => drop(AddToPlaylistResponse::deserialize(json).unwrap()),
        _ => {}
    }
    take_problems()
}

#[test]
fn the_catalog_is_understood() {
    let mut found = BTreeSet::new();
    for file in ["pages", "session"] {
        let path = format!("{ROOT}/crates/catalog/tests/golden/{file}.jsonl.gz");
        let mut lines = String::new();
        flate2::read::GzDecoder::new(fs::File::open(path).unwrap()).read_to_string(&mut lines).unwrap();
        for line in lines.lines() {
            let mut entry: Value = serde_json::from_str(line).unwrap();
            if entry["status"] == 200 {
                found.extend(problems(entry["endpoint"].clone().as_str().unwrap(), entry["json"].take()));
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}

/// The recordings aren't in the repository, so this passes without them.
#[test]
fn recorded_responses_are_understood() {
    let found: Vec<_> = ["apps/server/fixtures", "fixtures"].iter().map(|dir| Path::new(ROOT).join(dir).join("captured.json")).collect();
    let Some(path) = found.iter().find(|path| path.exists()) else {
        return eprintln!("skipped: no recordings");
    };
    let fixtures: Vec<Value> = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    let mut found = BTreeSet::new();
    for mut fixture in fixtures {
        let endpoint = fixture["endpoint"].as_str().unwrap().to_owned();
        found.extend(problems(&endpoint, fixture["response"].take()).into_iter().map(|p| format!("{endpoint}: {p}")));
    }
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn oddities_are_contained_and_noted() {
    let page = PageResponse::deserialize(serde_json::json!({ "contents": { "sectionListRenderer": { "contents": [
        { "brandNewRenderer": {} }, { "musicShelfRenderer": { "title": 7, "contents": [{ "messageRenderer": { "text": { "simpleText": "hi" } } }] } },
    ] } } }))
    .unwrap();
    assert_eq!(take_problems().len(), 2);
    let Some(Renderer::SectionListRenderer(list)) = page.contents else { panic!() };
    assert_eq!(list.contents[0], Renderer::Unknown("brandNewRenderer".into()));
    let Renderer::MusicShelfRenderer(shelf) = &list.contents[1] else { panic!() };
    let Renderer::MessageRenderer(message) = &shelf.contents[0] else { panic!() };
    assert_eq!((shelf.title.clone(), message.text.as_ref().unwrap().plain()), (None, "hi".into()));
}

#[test]
fn endpoints_are_read_by_rank() {
    let read = |json: Value| Endpoint::deserialize(json).unwrap();
    let both =
        read(serde_json::json!({ "likeEndpoint": { "status": "LIKE" }, "modalEndpoint": { "modal": {} }, "clickTrackingParams": "x" }));
    assert!(matches!(both, Endpoint::Modal(_)));
    assert_eq!(read(serde_json::json!({ "clickTrackingParams": "x", "oddCommand": {} })), Endpoint::Unknown("oddCommand".into()));
}

#[test]
fn lists_continue_in_every_known_way() {
    let part = |json: Value| PageResponse::deserialize(json).unwrap().into_next_part();
    let item = serde_json::json!({ "messageRenderer": {} });
    let old = part(
        serde_json::json!({ "continuationContents": { "gridContinuation": { "items": [item], "continuations": [{ "nextContinuationData": { "continuation": "a" } }] } } }),
    );
    assert_eq!((old.items.len(), old.token.as_deref()), (1, Some("a")));
    let new = part(serde_json::json!({ "onResponseReceivedActions": [{ "appendContinuationItemsAction": { "continuationItems": [
        item, { "continuationItemRenderer": { "continuationEndpoint": { "continuationCommand": { "token": "b" } } } },
    ] } }] }));
    assert_eq!((new.items.len(), new.token.as_deref()), (1, Some("b")));
    let empty = part(
        serde_json::json!({ "continuationContents": { "x": { "continuations": [{ "nextContinuationData": { "continuation": "a" } }] } } }),
    );
    assert_eq!(empty, ListPart::default());
}
