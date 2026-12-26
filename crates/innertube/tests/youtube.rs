#![cfg(feature = "youtube")]
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use avocado_innertube::youtube::{SongError, YouTube};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use wiremock::matchers::{body_partial_json, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const PLAYER: &str = include_str!("data/player.js");
const BASE_JS: &str = "/s/player/abc-123/player_es6.vflset/en_US/base.js";

fn body(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

async fn server() -> MockServer {
    let server = MockServer::start().await;
    let mut device = vec![Value::Null; 13];
    device.extend([json!("visitor"), json!("agent"), json!(67), json!("1.20260102.03.00")]);
    let boot = format!(")]}}'\n\n{}", json!([["yt.sw.adr", null, [[device]]]]));
    Mock::given(path("/sw.js_data")).respond_with(ResponseTemplate::new(200).set_body_string(boot)).mount(&server).await;
    server
}

fn client(server: &MockServer) -> YouTube {
    YouTube::with_origins(&server.uri(), &server.uri(), None)
}

async fn requests(server: &MockServer, path: &str) -> Vec<Request> {
    let all = server.received_requests().await.unwrap_or_default();
    all.into_iter().filter(|it| it.url.path() == path).collect()
}

#[tokio::test]
async fn lyrics_have_times_or_come_from_the_web() {
    let server = server().await;
    let phone = |id: &str, line: Value| {
        let data = json!({ "timedLyricsData": [line], "sourceMessage": "Source: Me", "experiments": "lots" });
        let model = json!({ "timedLyricsModel": { "lyricsData": data, "context": "lots" } });
        let element = json!({ "contents": { "elementRenderer": { "newElement": { "type": { "componentType": { "model": model } } } } } });
        let asked = json!({ "browseId": id, "context": { "client": { "clientName": "26" } } });
        Mock::given(body_partial_json(asked)).respond_with(ResponseTemplate::new(200).set_body_json(element)).mount(&server)
    };
    phone("MPLYt_timed", json!({ "lyricLine": "La", "cueRange": { "startTimeMilliseconds": "1500", "endTimeMilliseconds": "2000" } }))
        .await;
    phone("MPLYt_untimed", json!({ "lyricLine": "La" })).await;
    let web = json!({ "context": { "client": { "clientName": "WEB_REMIX" } } });
    Mock::given(body_partial_json(web))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "contents": "web" })))
        .mount(&server)
        .await;

    let youtube = client(&server);
    let ask = async |id: &str| youtube.forward("browse", body(json!({ "browseId": id }))).await;
    let timed = ask("MPLYt_timed").await;
    assert!(!timed.json.to_string().contains("lots"));
    let page = avocado_innertube::PageResponse::deserialize(timed.json).unwrap();
    let Some(avocado_innertube::Renderer::ElementRenderer(element)) = &page.contents else { panic!("{page:?}") };
    let lyrics = element.lyrics().unwrap();
    assert_eq!((lyrics.timed_lyrics_data[0].start(), lyrics.source_message.as_deref()), (Some(1.5), Some("Source: Me")));
    assert_eq!(page.lyrics().as_deref(), Some("La"));
    // The phone app has no better answer, or none at all
    for id in ["MPLYt_untimed", "MPLYt_refused"] {
        assert_eq!(ask(id).await.json, json!({ "contents": "web" }));
    }
}

#[tokio::test]
async fn reads_are_forwarded_as_the_web_client_without_cookies() {
    let server = server().await;
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/browse"))
        .and(query_param("prettyPrint", "false"))
        .respond_with(
            ResponseTemplate::new(200).insert_header("set-cookie", "SID=secret; Path=/").set_body_json(json!({ "contents": "real" })),
        )
        .mount(&server)
        .await;
    let youtube = client(&server);
    let ours = json!({ "context": { "client": { "clientName": "local" } }, "browseId": "VLX" });
    for _ in 0..2 {
        let reply = youtube.forward("browse", body(ours.clone())).await;
        assert_eq!((reply.status, reply.json), (200, json!({ "contents": "real" })));
    }
    let sent = requests(&server, "/youtubei/v1/browse").await;
    assert_eq!(
        sent[1].body_json::<Value>().unwrap(),
        json!({
            "browseId": "VLX",
            "context": {
                "client": {
                    "clientName": "WEB_REMIX", "clientVersion": "1.20260102.03.00", "visitorData": "visitor",
                    "hl": "en", "platform": "DESKTOP",
                },
                "user": { "lockedSafetyMode": false },
                "request": { "useSsl": true },
            },
        })
    );
    let header = |name: &str| sent[1].headers.get(name).and_then(|it| it.to_str().ok());
    assert_eq!(header("origin"), Some(server.uri().as_str()));
    assert_eq!(header("x-youtube-client-name"), Some("67"));
    assert_eq!(header("x-youtube-client-version"), Some("1.20260102.03.00"));
    assert_eq!(header("x-goog-visitor-id"), Some("visitor"));
    assert!(header("user-agent").is_some_and(|it| it.starts_with("Mozilla/5.0")));
    assert_eq!(header("cookie"), None);
    // One session does for both
    assert_eq!(requests(&server, "/sw.js_data").await.len(), 1);
}

#[tokio::test]
async fn writes_are_refused_without_asking_youtube() {
    let server = server().await;
    let youtube = client(&server);
    for endpoint in ["like/like", "player", "browse/edit_playlist", "../browse", ""] {
        let reply = youtube.forward(endpoint, Map::new()).await;
        assert_eq!(reply.status, 401);
        assert_eq!(reply.json["error"]["code"], 401);
        assert_eq!(reply.json["error"]["status"], "UNAUTHENTICATED");
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_rejected_session_is_replaced_and_failures_have_the_api_shape() {
    let server = server().await;
    let answers = [
        ResponseTemplate::new(400).set_body_json(json!({ "error": { "code": 400 } })),
        ResponseTemplate::new(200).set_body_string("<html>"),
        ResponseTemplate::new(500).set_body_json(json!({})),
    ];
    for answer in answers {
        Mock::given(path("/youtubei/v1/guide")).respond_with(answer).up_to_n_times(1).mount(&server).await;
    }
    let youtube = client(&server);
    let rejected = youtube.forward("guide", Map::new()).await;
    assert_eq!((rejected.status, &rejected.json["error"]["code"]), (400, &json!(400)));
    let page = youtube.forward("guide", Map::new()).await;
    assert_eq!(
        (page.status, page.json),
        (
            502,
            json!({ "error": {
                "code": 502, "message": "YouTube Music answered 200 without JSON.", "status": "UNAVAILABLE",
            } })
        )
    );
    assert_eq!(youtube.forward("guide", Map::new()).await.status, 500);
    assert_eq!(requests(&server, "/sw.js_data").await.len(), 2);
}

#[tokio::test]
async fn a_changed_session_is_a_failure_that_is_not_kept() {
    let server = MockServer::start().await;
    Mock::given(path("/sw.js_data")).respond_with(ResponseTemplate::new(200).set_body_string(")]}'\n[[]]")).mount(&server).await;
    let youtube = client(&server);
    for _ in 0..2 {
        let reply = youtube.forward("guide", Map::new()).await;
        assert_eq!(reply.status, 502);
        let message = &reply.json["error"]["message"];
        assert_eq!(message, "YouTube Music could not be reached.");
    }
    assert_eq!(requests(&server, "/sw.js_data").await.len(), 2);
}

/// A server with a player script and one song of `length` bytes, of which it sends those before `refuse_at`.
/// Returns the ranges that are asked for.
async fn song_server(length: usize, refuse_at: usize) -> (MockServer, Arc<Mutex<Vec<String>>>) {
    let server = server().await;
    let api = r"var scriptUrl = 'https:\/\/www.youtube.com\/s\/player\/abc-123\/www-widgetapi.vflset\/w.js';";
    Mock::given(path("/iframe_api")).respond_with(ResponseTemplate::new(200).set_body_string(api)).mount(&server).await;
    Mock::given(path(BASE_JS)).respond_with(ResponseTemplate::new(200).set_body_string(PLAYER)).mount(&server).await;
    let stream = format!("{}/videoplayback?n=abc&c=WEB_REMIX", server.uri());
    let cipher: String = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([("s", "12345"), ("sp", "sig"), ("url", stream.as_str())])
        .finish();
    let format = |itag: u32, mime: &str, bitrate: u32| {
        json!({
            "itag": itag, "mimeType": mime, "bitrate": bitrate, "contentLength": length.to_string(),
            "approxDurationMs": "200500", "loudnessDb": -1.5, "signatureCipher": cipher,
        })
    };
    let webm = "audio/webm; codecs=\"opus\"";
    Mock::given(path("/youtubei/v1/player"))
        .and(body_partial_json(json!({
            "videoId": "song", "racyCheckOk": true, "contentCheckOk": true,
            "context": { "client": { "clientName": "WEB_REMIX" } },
            "playbackContext": { "contentPlaybackContext": { "signatureTimestamp": 20001 } },
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "playabilityStatus": { "status": "OK" },
            "streamingData": { "adaptiveFormats": [
                format(137, "video/mp4", 4_000_000), format(249, webm, 50), format(251, webm, 130),
                format(140, "audio/mp4", 129),
            ] },
            "videoDetails": { "title": "Title", "author": "Artist" },
        })))
        .mount(&server)
        .await;
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    Mock::given(path("/videoplayback"))
        .and(query_param("n", "cba!"))
        .and(query_param("sig", "45123"))
        .and(query_param("cver", "1.20260102.03.00"))
        .respond_with(move |request: &Request| {
            let mut pairs = request.url.query_pairs();
            let (_, range) = pairs.find(|(key, _)| key == "range").unwrap();
            log.lock().unwrap().push(range.to_string());
            let (from, to) = range.split_once('-').unwrap();
            let (from, to): (usize, usize) = (from.parse().unwrap(), to.parse().unwrap());
            if from >= refuse_at {
                return ResponseTemplate::new(403);
            }
            let start = b"\x1a\x45\xdf\xa3\x81\0\x18\x53\x80\x67\x41\x00";
            let bytes = (from..=to).map(|at| start.get(at).copied().unwrap_or(0));
            ResponseTemplate::new(200).set_body_bytes(bytes.collect::<Vec<u8>>()).set_delay(Duration::from_millis(20))
        })
        .mount(&server)
        .await;
    (server, asked)
}

#[tokio::test]
async fn a_song_is_read_in_order_up_to_where_youtube_refuses() {
    let (server, asked) = song_server(1_000_000, 524_288).await;
    let youtube = client(&server);
    // At the same time, then once more
    let (a, b) = tokio::join!(youtube.song("song"), youtube.song("song"));
    let (a, b) = (a.unwrap(), b.unwrap());
    let c = youtube.song("song").await.unwrap();
    assert!(Arc::ptr_eq(&a, &b) && Arc::ptr_eq(&a, &c));
    assert_eq!(a.audio.len(), 524_288);
    // It was cut short, so it no longer says how long it is
    assert_eq!(a.audio.read(10, 2).unwrap()[..], [0x7f, 0xff]);
    assert_eq!(a.mime_type, "audio/webm; codecs=\"opus\"");
    assert_eq!(*asked.lock().unwrap(), ["0-262143", "262144-524287", "524288-786431"]);
    assert_eq!(requests(&server, "/youtubei/v1/player").await.len(), 1);
    assert_eq!(
        a.player_response,
        json!({
            "playabilityStatus": { "status": "OK" },
            "streamingData": {
                "expiresInSeconds": "21540",
                "adaptiveFormats": [{
                    "itag": 251, "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 130, "loudnessDb": -1.5,
                    "url": "/videoplayback?id=song&itag=251&source=youtube", "contentLength": "524288",
                    "approxDurationMs": "200500", "servedDurationMs": "105119",
                }],
            },
            "videoDetails": { "videoId": "song", "title": "Title", "author": "Artist", "lengthSeconds": "201" },
        })
    );
}

#[tokio::test]
async fn with_a_token_a_song_plays_while_it_downloads() {
    // Without a token there would be nothing
    let (server, asked) = song_server(2_000_000, 0).await;
    let guard = r#"globalThis.guard = { a(program, ready) {
        ready((report, [, , signals]) => {
            signals.push(async (integrity) => async (binding) => new Uint8Array([...integrity, ...binding]));
            report(program + "!");
        });
        return [];
    } }"#;
    Mock::given(path("/api/jnn/v1/Create"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([["id", [guard], null, "hash", "program", "guard"]])))
        .mount(&server)
        .await;
    Mock::given(path("/api/jnn/v1/GenerateIT"))
        .and(body_partial_json(json!(["O43z0dpjhgX20SCx4KAo", "program!"])))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!(["AAEC", 43200, 100])))
        .mount(&server)
        .await;
    let log = Arc::new(Mutex::new(Vec::new()));
    let parts = log.clone();
    Mock::given(path("/videoplayback"))
        // The integrity token's bytes, then the id
        .and(query_param("pot", "AAECc29uZw"))
        .respond_with(move |request: &Request| {
            let (_, range) = request.url.query_pairs().find(|(key, _)| key == "range").unwrap();
            let (from, to) = range.split_once('-').unwrap();
            let (from, to): (usize, usize) = (from.parse().unwrap(), to.parse().unwrap());
            parts.lock().unwrap().push(from / 262_144);
            ResponseTemplate::new(200).set_body_bytes(vec![(from / 262_144) as u8; to + 1 - from]).set_delay(Duration::from_millis(50))
        })
        .with_priority(1)
        .mount(&server)
        .await;

    let youtube = client(&server);
    let song = youtube.song("song").await.unwrap();
    assert_eq!(song.player_response["streamingData"]["adaptiveFormats"][0].get("servedDurationMs"), None);
    // Its start and its end are there first, and then what is listened to
    let audio = song.audio.clone();
    let read = move || (audio.read(5 * 262_144 + 10, 4).unwrap(), audio.read(262_144 - 1, 9).unwrap(), audio.read(1_999_999, 9).unwrap());
    let (middle, edge, end) = tokio::task::spawn_blocking(read).await.unwrap();
    assert_eq!((&middle[..], &edge[..], &end[..]), (&[5; 4][..], &[0][..], &[7][..]));
    assert!(song.audio.read(2_000_000, 1).unwrap().is_empty());
    let audio = song.audio.clone();
    tokio::task::spawn_blocking(move || (0..8).for_each(|part| drop(audio.read(part * 262_144, 1).unwrap()))).await.unwrap();
    let mut parts = log.lock().unwrap().clone();
    assert!(parts.iter().position(|part| *part == 5) < parts.iter().position(|part| *part == 4), "{parts:?}");
    parts.sort_unstable();
    assert_eq!(parts, [0, 1, 2, 3, 4, 5, 6, 7]);
    assert!(asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_whole_song_ends_with_a_short_range_and_stays_as_it_is() {
    let (server, asked) = song_server(300_000, usize::MAX).await;
    let song = client(&server).song("song").await.unwrap();
    assert_eq!(song.audio.len(), 300_000);
    assert_eq!(song.audio.read(10, 2).unwrap()[..], [0x41, 0x00]);
    assert_eq!(*asked.lock().unwrap(), ["0-262143", "262144-299999"]);
    let format = &song.player_response["streamingData"]["adaptiveFormats"][0];
    assert_eq!(format.get("servedDurationMs"), None);
}

#[tokio::test]
async fn a_song_refused_from_the_first_byte_is_not_kept_and_has_the_player_looked_up_again() {
    let (server, asked) = song_server(300_000, 0).await;
    let youtube = client(&server);
    for _ in 0..2 {
        let refused = youtube.song("song").await.err().unwrap();
        let reason = "YouTube refused to send this song.";
        assert_eq!(refused, SongError::Refused(reason.into()));
    }
    assert_eq!(asked.lock().unwrap().len(), 2);
    assert_eq!(requests(&server, "/iframe_api").await.len(), 2);
    // It was still the same player
    assert_eq!(requests(&server, BASE_JS).await.len(), 1);
}

#[tokio::test]
async fn a_song_that_youtube_wont_play_says_why() {
    let (server, _) = song_server(1, 0).await;
    let answers = [
        (json!({ "status": "LOGIN_REQUIRED", "reason": "Sign in." }), "Sign in."),
        (json!({ "status": "UNPLAYABLE" }), "This song is not available."),
        (json!({ "status": "ERROR", "reason": "Video unavailable" }), "This song is not available."),
        (json!({ "status": "OK" }), "This song is not available."),
    ];
    let youtube = client(&server);
    for (status, reason) in answers {
        let _mock = Mock::given(path("/youtubei/v1/player"))
            .and(body_partial_json(json!({ "videoId": "other" })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "playabilityStatus": status })))
            .mount_as_scoped(&server)
            .await;
        let refused = youtube.song("other").await.err().unwrap();
        assert_eq!(refused, SongError::Refused(reason.into()));
    }
    let result = youtube.song("unknown").await.err().unwrap();
    assert!(matches!(result, SongError::Unreachable(_)), "{result:?}");
}

#[tokio::test]
async fn the_player_script_is_kept_on_disk_and_replaced_when_damaged() {
    let (server, _) = song_server(1000, usize::MAX).await;
    let directory = tempfile::tempdir().unwrap();
    let cache = directory.path().join("player");
    let play = async || {
        let cache = Some(cache.clone());
        let youtube = YouTube::with_origins(&server.uri(), &server.uri(), cache);
        youtube.song("song").await.unwrap();
        requests(&server, BASE_JS).await.len()
    };
    assert_eq!(play().await, 1);
    assert_eq!(play().await, 1);
    let file = std::fs::read_dir(&cache).unwrap().next().unwrap().unwrap();
    let good = std::fs::read_to_string(file.path()).unwrap();
    // Cut short, and whole but of no use
    for (damaged, downloads) in [(good[..good.len() / 2].to_owned(), 2), (good.replace("return build", "return nothing"), 3)] {
        std::fs::write(file.path(), damaged).unwrap();
        assert_eq!(play().await, downloads);
        assert_eq!(std::fs::read_to_string(file.path()).unwrap(), good);
    }
}

/// Asks YouTube itself: `cargo test -p avocado-innertube -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs YouTube"]
async fn a_real_song_plays() {
    let directory = tempfile::tempdir().unwrap();
    for state in ["cold", "warm, new process", "warm"] {
        let youtube = YouTube::new(Some(directory.path().to_owned()));
        if state == "warm" {
            // Leaves only the song to be fetched
            let other = youtube.song("zABLecsR5UE").await.unwrap();
            println!("another song: {} bytes", other.audio.len());
        }
        let start = Instant::now();
        let song = youtube.song("hLQl3WQQoQ0").await.unwrap();
        println!("{state}: {} bytes, starts after {:?}, {}", song.audio.len(), start.elapsed(), song.player_response);
        let format = &song.player_response["streamingData"]["adaptiveFormats"][0];
        assert_eq!(format.get("servedDurationMs"), None, "it was cut short");
        // Every part of it arrives
        let audio = song.audio.clone();
        let read = tokio::task::spawn_blocking(move || {
            let mut at = 0;
            while at < audio.len() {
                at += audio.read(at, usize::MAX).unwrap().len() as u64;
            }
            at
        });
        assert_eq!(read.await.unwrap(), song.audio.len());
        println!("{state}: whole after {:?}", start.elapsed());
        assert!(song.mime_type.starts_with("audio/"));
        let reply = youtube.forward("guide", Map::new()).await;
        assert_eq!(reply.status, 200);
    }
}
