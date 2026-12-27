#![cfg(feature = "youtube")]
use avocado_innertube::youtube::YouTube;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use wiremock::matchers::{body_partial_json, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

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
    YouTube::with_origin(&server.uri())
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
                    "clientName": "WEB_REMIX", "clientVersion": "1.20261213.16.00", "visitorData": "visitor",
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
    assert_eq!(header("x-youtube-client-version"), Some("1.20261213.16.00"));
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
