//! Signed in, against a Google that is made up.
#![cfg(feature = "youtube")]
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
};

use avocado_innertube::youtube::{Channel, Cookie, Login, YouTube};
use serde_json::{Map, Value, json};
use wiremock::{
    Mock, MockServer, Request, Respond, ResponseTemplate,
    matchers::{method, path},
};

/// Accepts one value of the cookie that changes, and hands out the next when asked to renew.
#[derive(Clone, Default)]
struct Google(Arc<State>);
#[derive(Default)]
struct State {
    /// What the changing cookie has to be.
    turn: AtomicUsize,
    over: AtomicBool,
    renewals: AtomicUsize,
    history: AtomicUsize,
}
impl Google {
    fn knows(&self, request: &Request) -> bool {
        let cookies = request.headers.get("cookie").and_then(|it| it.to_str().ok()).unwrap_or_default();
        !self.0.over.load(SeqCst) && cookies.contains("SAPISID=secret") && cookies.contains(&format!("PSIDTS={}", self.0.turn.load(SeqCst)))
    }
}
impl Respond for Google {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let (known, state) = (self.knows(request), &self.0);
        let ok = |json: Value| ResponseTemplate::new(200).set_body_json(json);
        match request.url.path() {
            "/renew" if state.over.load(SeqCst) => ResponseTemplate::new(401),
            "/renew" => {
                state.renewals.fetch_add(1, SeqCst);
                let cookie = format!("PSIDTS={}; Path=/; Max-Age=1000", state.turn.load(SeqCst));
                ResponseTemplate::new(200).append_header("set-cookie", cookie.as_str())
            }
            "/" => ResponseTemplate::new(200).set_body_string(format!(
                r#"<script>ytcfg.set({{"INNERTUBE_CLIENT_VERSION":"1.2","VISITOR_DATA":"visitor","LOGGED_IN":{known},"SESSION_INDEX":"0","DATASYNC_ID":"42||"}});</script>"#
            )),
            "/logout" => {
                state.over.store(true, SeqCst);
                ResponseTemplate::new(200)
            }
            "/stats" if known => {
                state.history.fetch_add(1, SeqCst);
                ResponseTemplate::new(204)
            }
            _ if !known || request.headers.get("authorization").is_none() => ResponseTemplate::new(401).set_body_json(json!({})),
            "/youtubei/v1/player" => {
                let stats = format!("http://{}/stats?a=1", request.headers["host"].to_str().unwrap());
                ok(json!({ "playbackTracking": { "videostatsPlaybackUrl": { "baseUrl": stats } } }))
            }
            "/youtubei/v1/account/accounts_list" => ok(json!({ "accountItem": { "accountName": { "simpleText": "Mira" } } })),
            _ => ok(json!({ "status": "STATUS_SUCCEEDED" })).append_header("set-cookie", "PSIDCC=fresh; Path=/"),
        }
    }
}

struct Trial {
    google: Google,
    server: MockServer,
    youtube: YouTube,
    kept: Arc<Mutex<Option<Login>>>,
}
fn cookie(name: &str, value: &str) -> Cookie {
    let domain = "127.0.0.1".into();
    Cookie { name: name.into(), value: value.into(), domain, path: "/".into(), expires: None, since: 0 }
}
impl Trial {
    /// `renewed`: when, in seconds since 1970.
    async fn start(renewed: i64, channel: Option<&str>) -> Self {
        let (google, server) = (Google::default(), MockServer::start().await);
        for verb in ["GET", "POST"] {
            Mock::given(method(verb)).respond_with(google.clone()).mount(&server).await;
        }
        let channel = Channel { id: channel.map(Into::into), ..Channel::default() };
        let cookies = vec![cookie("SAPISID", "secret"), cookie("PSIDTS", "0")];
        let login = Login { cookies, agent: "Browser/1".into(), channel, renewed };
        let kept = Arc::new(Mutex::new(None));
        let keep = kept.clone();
        let keep = Arc::new(move |login: &Login| *keep.lock().unwrap() = Some(login.clone()));
        let youtube = YouTube::signed_in_at(&server.uri(), &format!("{}/renew", server.uri()), login, keep);
        Self { google, server, youtube, kept }
    }
    async fn ask(&self, endpoint: &str) -> u16 {
        self.youtube.forward(endpoint, Map::new()).await.status
    }
    async fn asked(&self, path: &str) -> Vec<Request> {
        let all = self.server.received_requests().await.unwrap();
        all.into_iter().filter(|request| request.url.path() == path).collect()
    }
    fn renewals(&self) -> usize {
        self.google.0.renewals.load(SeqCst)
    }
}
/// Far from being old.
const NEVER_OLD: i64 = i64::MAX / 2;

#[tokio::test]
async fn requests_are_the_listeners() {
    let trial = Trial::start(NEVER_OLD, Some("page")).await;
    assert_eq!(trial.ask("like/like").await, 200);
    let sent = trial.asked("/youtubei/v1/like/like").await.remove(0);
    let header = |name: &str| sent.headers.get(name).and_then(|it| it.to_str().ok()).unwrap_or_default().to_owned();
    assert!(header("authorization").starts_with("SAPISIDHASH ") && header("authorization").ends_with("_u"));
    assert_eq!((header("x-goog-pageid"), header("x-goog-authuser")), ("page".into(), "0".into()));
    assert_eq!((header("user-agent"), header("x-goog-visitor-id")), ("Browser/1".into(), "visitor".into()));
    assert_eq!(sent.body_json::<Value>().unwrap()["context"]["user"]["onBehalfOfUser"], "page");
    // What the answer set is kept, and sent from now on
    assert!(trial.kept.lock().unwrap().as_ref().unwrap().cookies.iter().any(|cookie| cookie.value == "fresh"));
    trial.ask("guide").await;
    assert!(trial.asked("/youtubei/v1/guide").await[0].headers["cookie"].to_str().unwrap().contains("PSIDCC=fresh"));
    assert_eq!(trial.renewals(), 0);
    assert_eq!(trial.ask("account/set_setting").await, 401, "only what the app is for");
}

#[tokio::test]
async fn old_cookies_are_renewed_once() {
    let trial = Trial::start(0, None).await;
    trial.google.0.turn.store(1, SeqCst);
    let (a, b, c) = tokio::join!(trial.ask("guide"), trial.ask("browse"), trial.ask("next"));
    assert_eq!([a, b, c], [200; 3]);
    assert_eq!(trial.renewals(), 1);
    assert!(trial.kept.lock().unwrap().as_ref().unwrap().renewed > 0);
}

#[tokio::test]
async fn a_refusal_is_answered_with_new_cookies() {
    let trial = Trial::start(NEVER_OLD, None).await;
    assert_eq!(trial.ask("guide").await, 200);
    trial.google.0.turn.store(1, SeqCst);
    assert_eq!(trial.ask("like/like").await, 200);
    assert_eq!((trial.renewals(), trial.youtube.has_ended()), (1, false));
}

#[tokio::test]
async fn a_login_that_is_over_is_said_to_be() {
    let trial = Trial::start(NEVER_OLD, None).await;
    trial.google.0.over.store(true, SeqCst);
    let reply = trial.youtube.forward("guide", Map::new()).await;
    assert_eq!(reply.status, 401);
    assert!(reply.json["error"]["message"].as_str().unwrap().contains("Sign in again"));
    assert!(trial.youtube.has_ended() && trial.youtube.access().await.is_none());
}

#[tokio::test]
async fn channels_history_and_signing_out() {
    let trial = Trial::start(NEVER_OLD, None).await;
    assert_eq!(trial.youtube.channels().await.unwrap()[0].name, "Mira");
    trial.youtube.played("aaaaaaaaaaa").await.unwrap();
    assert_eq!(trial.google.0.history.load(SeqCst), 1);
    let told = trial.asked("/stats").await.remove(0);
    let nonce = told.url.query_pairs().find(|(name, _)| name == "cpn").unwrap().1.len();
    assert_eq!(nonce, 16);
    assert_eq!(trial.youtube.access().await.unwrap().user.as_deref(), Some("42"));
    trial.youtube.sign_out().await.unwrap();
}

#[tokio::test]
async fn cookies_are_not_sent_to_strangers() {
    let trial = Trial::start(NEVER_OLD, None).await;
    trial.server.reset().await;
    let stats = json!({ "playbackTracking": { "videostatsPlaybackUrl": { "baseUrl": "http://youtube.com.example/stats" } } });
    Mock::given(path("/youtubei/v1/player")).respond_with(ResponseTemplate::new(200).set_body_json(stats)).mount(&trial.server).await;
    Mock::given(path("/")).respond_with(trial.google.clone()).mount(&trial.server).await;
    assert!(trial.youtube.played("aaaaaaaaaaa").await.unwrap_err().contains("strange"));
}
