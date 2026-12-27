//! Every response we know of is understood: nothing unknown, nothing of an unexpected shape.
use std::{collections::BTreeSet, fs, io::Read};

use avocado_innertube::*;
use serde::Deserialize;
use serde_json::{Value, json};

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
        let path = format!("{ROOT}/crates/testkit/tests/golden/{file}.jsonl.gz");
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

#[tokio::test]
#[ignore = "needs YouTube"]
async fn real_answers_are_understood() {
    let youtube = youtube::YouTube::new();
    let mut found = BTreeSet::new();
    for (endpoint, body) in [
        ("browse", json!({ "browseId": "FEmusic_home" })),
        ("browse", json!({ "browseId": "FEmusic_explore" })),
        ("search", json!({ "query": "daft punk" })),
        ("browse", json!({ "browseId": "FEmusic_charts" })),
        ("browse", json!({ "browseId": "FEmusic_moods_and_genres" })),
        // A podcast, one of its episodes, a channel and the credits of a song
        ("browse", json!({ "browseId": "MPSPPLk1Sqn_f33KuWf3tW9BBe_4TP7x8l0m3T" })),
        ("browse", json!({ "browseId": "MPED3B2HRPuwylE" })),
        ("browse", json!({ "browseId": "UCbjpJn-Cr8z1qgglvFZDA_g" })),
        ("browse", json!({ "browseId": "MPTC0Tl08kTvod0" })),
        ("next", json!({ "videoId": "dQw4w9WgXcQ", "playlistId": "RDAMVMdQw4w9WgXcQ" })),
    ] {
        let reply = youtube.forward(endpoint, body.as_object().unwrap().clone()).await;
        assert!(reply.is_ok(), "{endpoint}: {}", reply.status);
        found.extend(problems(endpoint, reply.json).into_iter().map(|problem| format!("{endpoint}: {problem}")));
    }
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn oddities_are_contained_and_noted() {
    let page = PageResponse::deserialize(json!({ "contents": { "sectionListRenderer": { "contents": [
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
    let both = read(json!({ "likeEndpoint": { "status": "LIKE" }, "modalEndpoint": { "modal": {} }, "clickTrackingParams": "x" }));
    assert!(matches!(both, Endpoint::Modal(_)));
    assert_eq!(read(json!({ "clickTrackingParams": "x", "oddCommand": {} })), Endpoint::Unknown("oddCommand".into()));
}

#[test]
fn lists_continue_in_every_known_way() {
    let part = |json: Value| PageResponse::deserialize(json).unwrap().into_next_part();
    let item = json!({ "messageRenderer": {} });
    let old = part(
        json!({ "continuationContents": { "gridContinuation": { "items": [item], "continuations": [{ "nextContinuationData": { "continuation": "a" } }] } } }),
    );
    assert_eq!((old.items.len(), old.token.as_deref()), (1, Some("a")));
    let new = part(json!({ "onResponseReceivedActions": [{ "appendContinuationItemsAction": { "continuationItems": [
        item, { "continuationItemRenderer": { "continuationEndpoint": { "continuationCommand": { "token": "b" } } } },
    ] } }] }));
    assert_eq!((new.items.len(), new.token.as_deref()), (1, Some("b")));
    let empty =
        part(json!({ "continuationContents": { "x": { "continuations": [{ "nextContinuationData": { "continuation": "a" } }] } } }));
    assert_eq!(empty, ListPart::default());
}

#[test]
fn a_question_leads_to_what_it_asks_about() {
    let delete = json!({ "deletePlaylistEndpoint": { "playlistId": "PL1" } });
    for field in ["serviceEndpoint", "navigationEndpoint", "command"] {
        let question = json!({ "confirmDialogEndpoint": { "content": { "confirmDialogRenderer": {
            "title": { "runs": [{ "text": "Delete playlist" }] },
            "dialogMessages": [{ "runs": [{ "text": "Are you sure?" }] }],
            "confirmButton": { "buttonRenderer": { "text": { "runs": [{ "text": "Delete" }] }, field: delete } },
        } } } });
        let Endpoint::Confirm(question) = serde_json::from_value(question).unwrap() else { panic!("no question") };
        assert_eq!(question.dialog_messages.len(), 1);
        assert!(matches!(question.action(), Some(Endpoint::DeletePlaylist(playlist)) if playlist.playlist_id == "PL1"));
    }
}

#[test]
fn unsubscribing_is_a_question_and_own_playlists_have_a_header() {
    let unsubscribe = json!({ "signalServiceEndpoint": { "signal": "CLIENT_SIGNAL", "actions": [{ "openPopupAction": { "popup": {
        "confirmDialogRenderer": { "confirmButton": { "buttonRenderer": {
            "serviceEndpoint": { "unsubscribeEndpoint": { "channelIds": ["UC1"] } },
        } } },
    } } }] } });
    let Endpoint::Confirm(question) = serde_json::from_value(unsubscribe).unwrap() else { panic!("no question") };
    assert!(matches!(question.action(), Some(Endpoint::Unsubscribe(channels)) if channels.channel_ids == ["UC1"]));

    let header = json!({ "musicResponsiveHeaderRenderer": { "title": { "runs": [{ "text": "Mine" }] } } });
    let own = json!({ "musicEditablePlaylistDetailHeaderRenderer": { "header": header, "editHeader": {} } });
    let Renderer::MusicResponsiveHeaderRenderer(header) = serde_json::from_value(own).unwrap() else { panic!("no header") };
    assert_eq!(header.title.plain(), "Mine");
}

#[test]
fn the_next_part_can_be_one_of_several_commands() {
    let command = json!({ "continuationCommand": { "token": "t" } });
    for endpoint in [command.clone(), json!({ "commandExecutorCommand": { "commands": [{ "someCommand": {} }, command] } })] {
        let last = Renderer::deserialize(json!({ "continuationItemRenderer": { "continuationEndpoint": endpoint } })).unwrap();
        assert_eq!(ListPart::new(vec![last], &[]).token.as_deref(), Some("t"));
    }
}

#[test]
fn an_odd_item_does_not_take_the_others_with_it() {
    let chip = json!({ "chipCloudChipRenderer": { "text": { "simpleText": "Fine" } } });
    let cloud = ChipCloudRenderer::deserialize(json!({ "chips": [{ "somethingNewRenderer": {} }, chip] })).unwrap();
    assert_eq!(cloud.chips.iter().map(|chip| chip.text.as_ref().unwrap().plain()).collect::<Vec<_>>(), ["Fine"]);
    assert_eq!(take_problems().len(), 1);
}

#[test]
fn what_other_commands_are_wrapped_around_is_found() {
    let read = |json: Value| Endpoint::deserialize(json).unwrap();
    let reload = json!({ "browseSectionListReloadEndpoint": { "continuation": { "reloadContinuationData": { "continuation": "t" } } } });
    let commands = json!([{ "clickTrackingParams": "x", "musicCheckboxFormItemMutatedCommand": {} }, reload]);
    for command in [
        reload.clone(),
        json!({ "commandExecutorCommand": { "commands": commands } }),
        json!({ "executeEntityCommand": { "onDone": { "commandExecutorCommand": { "commands": commands } } } }),
    ] {
        assert_eq!(read(command), Endpoint::ReloadSections("t".into()));
    }
    let unknown = read(json!({ "executeEntityCommand": { "entityCommand": { "trackingParams": "x", "newCommand": {} } } }));
    assert_eq!(unknown, Endpoint::Unknown("executeEntityCommand (entityCommand, newCommand)".into()));
}
