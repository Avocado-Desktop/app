//! Google and YouTube Music for who is signed in, made up, with the components that a profile of theirs needs.
use std::sync::{Arc, Mutex, MutexGuard};

use flate2::{Compression, write::GzEncoder};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use wiremock::{
    Mock, MockServer, Request, Respond, ResponseTemplate,
    matchers::{any, path},
};

/// In every login.
pub const SECRET: &str = "very-secret-cookie";
/// A song that needs an account.
pub const GUARDED: &str = "aaaaaaaaaaa";
pub const OPEN: &str = "bbbbbbbbbbb";

#[derive(Clone, Default)]
struct Answers(Arc<Mutex<State>>);
/// Logins are numbered.
#[derive(Default)]
pub struct State {
    /// The numbers that are accepted.
    pub sessions: Vec<String>,
    /// Doesn't end a login when told to.
    pub stubborn: bool,
    /// Has no list of channels, only a menu that names the account.
    pub listless: bool,
    pub premium: bool,
    pub likes: usize,
    pub history: Vec<String>,
}
impl Respond for Answers {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut state = self.0.lock().unwrap();
        let cookies = request.headers.get("cookie").and_then(|it| it.to_str().ok()).unwrap_or_default();
        let number = cookies.split("; ").find_map(|cookie| cookie.strip_prefix("LOGIN_INFO=")).unwrap_or_default().to_owned();
        let known = cookies.contains(SECRET) && state.sessions.contains(&number);
        let ok = |json: Value| ResponseTemplate::new(200).set_body_json(json);
        let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
        // Each account has a user of its own: that of login 9 is somebody else
        let user = if number == "9" { "somebody" } else { "mira" };
        match request.url.path() {
            "/" => ResponseTemplate::new(200)
                .set_body_string(format!(r#"ytcfg.set({{"VISITOR_DATA":"v","LOGGED_IN":{known},"DATASYNC_ID":"{user}||"}});"#)),
            "/renew" => ResponseTemplate::new(if known { 200 } else { 401 }),
            "/logout" => {
                if !state.stubborn {
                    state.sessions.retain(|it| *it != number);
                }
                ResponseTemplate::new(200)
            }
            "/stats" if known => {
                state.history.push(request.url.query().unwrap_or_default().into());
                ResponseTemplate::new(204)
            }
            "/youtubei/v1/account/accounts_list" if known && state.listless => ok(json!({ "actions": [] })),
            "/youtubei/v1/account/account_menu" if known => ok(json!({ "actions": [{ "openPopupAction": { "popup": {
                "activeAccountHeaderRenderer": {
                    "accountName": { "runs": [{ "text": "Mira O." }] },
                    "accountPhoto": { "thumbnails": [{ "url": "https://photos.example/mira=s88-c" }] },
                },
            } } }] })),
            "/youtubei/v1/account/accounts_list" if known => {
                let item = |name: &str, tokens: Value| {
                    json!({ "accountItem": {
                        "accountName": { "simpleText": name }, "channelHandle": { "simpleText": format!("@{name}") },
                        "serviceEndpoint": { "selectActiveIdentityEndpoint": { "supportedTokens": tokens } },
                    } })
                };
                ok(json!([item("mira", json!([])), item("band", json!([{ "pageIdToken": { "pageId": "7" } }]))]))
            }
            "/youtubei/v1/guide" if known => {
                let upgrade = if state.premium { Value::Null } else { json!({ "browseId": "SPunlimited" }) };
                let entry = json!({ "guideEntryRenderer": {
                    "formattedTitle": { "runs": [{ "text": "Rainy days" }] },
                    "navigationEndpoint": { "browseEndpoint": { "browseId": "VLPL1" } },
                } });
                ok(json!({ "items": [entry, upgrade] }))
            }
            "/youtubei/v1/browse" if known && body["continuation"] == "party" => {
                let card = json!({ "musicTwoRowItemRenderer": { "title": { "runs": [{ "text": "Loud" }] } } });
                ok(json!({ "continuationContents": { "sectionListContinuation": { "contents": [{ "musicCarouselShelfRenderer": {
                    "contents": [card],
                } }] } } }))
            }
            "/youtubei/v1/browse" if known && (body["browseId"] == "VLsorted" || body["continuation"] == "newest") => {
                let newest = json!({ "browseSectionListReloadEndpoint": { "continuation": { "reloadContinuationData": {
                    "continuation": "newest",
                } } } });
                let options = json!([{ "title": "Usual", "selected": true }, { "title": "Newest", "navigationEndpoint": newest }]);
                let menu = json!({ "sortFilterSubMenuRenderer": { "subMenuItems": options } });
                let title = if body["continuation"].is_null() { "First song" } else { "Last song" };
                let song = json!({ "musicResponsiveListItemRenderer": { "flexColumns": [{ "musicResponsiveListItemFlexColumnRenderer": {
                    "text": { "runs": [{ "text": title, "navigationEndpoint": { "watchEndpoint": { "videoId": OPEN } } }] },
                } }] } });
                let list = json!([{ "musicPlaylistShelfRenderer": {
                    "header": { "musicSideAlignedItemRenderer": { "startItems": [menu] } }, "contents": [song],
                } }]);
                if title == "Last song" {
                    return ok(json!({ "continuationContents": { "sectionListContinuation": { "contents": list } } }));
                }
                let edit = json!({ "buttonRenderer": {
                    "text": { "runs": [{ "text": "In the header" }] }, "navigationEndpoint": { "playlistEditorEndpoint": { "playlistId": "sorted" } },
                } });
                let header = json!({ "musicResponsiveHeaderRenderer": { "title": { "runs": [{ "text": "Sorted" }] }, "buttons": [edit] } });
                ok(json!({ "contents": { "twoColumnBrowseResultsRenderer": {
                    "tabs": [{ "tabRenderer": { "content": { "sectionListRenderer": { "contents": [header] } } } }],
                    "secondaryContents": { "sectionListRenderer": { "contents": list } },
                } } }))
            }
            "/youtubei/v1/browse" if known && (body["browseId"] == "MPSPshow" || body["continuation"] == "oldest") => {
                let runs = |text: &str| json!({ "runs": [{ "text": text }] });
                let oldest = !body["continuation"].is_null();
                let order = |name: &str| {
                    json!({ "menuNavigationItemRenderer": { "text": runs(name), "navigationEndpoint": {
                    "browseSectionListReloadEndpoint": { "continuation": { "reloadContinuationData": { "continuation": "oldest" } } },
                } } })
                };
                let popup = json!({ "popup": { "menuPopupRenderer": { "items": [order("Latest"), order("Oldest")] } } });
                let header = json!({ "chipCloudRenderer": { "chips": [{ "chipCloudChipRenderer": {
                    "text": runs(if oldest { "Oldest" } else { "Latest" }), "navigationEndpoint": { "openPopupAction": popup },
                } }] } });
                let list = json!([{ "musicMultiRowListItemRenderer": {
                    "title": runs(if oldest { "Episode 1" } else { "Episode 9" }), "description": runs("What it is about"),
                } }]);
                ok(if oldest {
                    // As the real one does it
                    json!({ "continuationContents": {
                        "sectionListContinuation": { "header": header }, "musicShelfContinuation": { "contents": list },
                    } })
                } else {
                    json!({ "contents": { "sectionListRenderer": {
                        "header": header, "contents": [{ "musicShelfRenderer": { "contents": list } }],
                    } } })
                })
            }
            "/youtubei/v1/browse" if known && body["browseId"] == "MPTCsong" => {
                let part = json!({ "dismissableDialogContentSectionRenderer": {
                    "title": { "runs": [{ "text": "Written by" }] }, "subtitle": { "runs": [{ "text": "Mira" }] },
                } });
                ok(json!({ "onResponseReceivedActions": [{ "openPopupAction": { "popup": { "dismissableDialogRenderer": {
                    "title": "Song credits", "sections": [part],
                } } } }] }))
            }
            "/youtubei/v1/browse" if known => {
                let whose = body["context"]["user"]["onBehalfOfUser"].as_str().unwrap_or("mira").to_owned();
                let playlist = json!({ "musicTwoRowItemRenderer": {
                    "title": { "runs": [{ "text": "Rain on Home" }] },
                    "navigationEndpoint": { "browseEndpoint": { "browseId": "VLPL1" } },
                } });
                let shelf = json!({ "musicCarouselShelfRenderer": {
                    "header": { "musicCarouselShelfBasicHeaderRenderer": { "title": { "runs": [{ "text": "Yours" }] } } },
                    "contents": [playlist],
                } });
                ok(json!({
                    "page": format!("{} of {whose}", body["browseId"].as_str().unwrap_or_default()),
                    "contents": { "sectionListRenderer": { "contents": [shelf], "header": { "chipCloudRenderer": { "chips": [{ "chipCloudChipRenderer": {
                        "text": { "runs": [{ "text": "Party" }] },
                        "navigationEndpoint": { "browseSectionListReloadEndpoint": { "continuation": { "reloadContinuationData": { "continuation": "party" } } } },
                    } }] } } } },
                }))
            }
            // The song is in there already
            "/youtubei/v1/browse/edit_playlist" if known => ok(json!({ "status": "STATUS_FAILED" })),
            // It goes on being listed, as it can at YouTube
            "/youtubei/v1/playlist/delete" if known => ok(json!({})),
            "/youtubei/v1/like/like" if known => {
                state.likes += 1;
                ok(json!({ "status": "STATUS_SUCCEEDED" }))
            }
            "/youtubei/v1/player" if known && body.pointer("/playbackContext/contentPlaybackContext/signatureTimestamp").is_none() => {
                ok(json!({ "playabilityStatus": { "status": "UNPLAYABLE" } }))
            }
            "/youtubei/v1/player" if known => {
                let url = format!("http://{}/stats?docid={}", request.headers["host"].to_str().unwrap(), body["videoId"].as_str().unwrap());
                ok(json!({ "playbackTracking": { "videostatsPlaybackUrl": { "baseUrl": url } } }))
            }
            "/youtubei/v1/next" if known => {
                let id = body["videoId"].as_str().unwrap_or(OPEN);
                let song = json!({ "playlistPanelVideoRenderer": { "videoId": id, "title": { "runs": [{ "text": "A song" }] } } });
                ok(
                    json!({ "contents": { "singleColumnMusicWatchNextResultsRenderer": { "tabbedRenderer": { "watchNextTabbedResultsRenderer": {
                    "tabs": [{ "tabRenderer": { "content": { "musicQueueRenderer": { "content": { "playlistPanelRenderer": {
                        "contents": [song],
                    } } } } } }],
                } } } } }),
                )
            }
            _ => ResponseTemplate::new(401).set_body_json(json!({})),
        }
    }
}

/// Finds a sound only with a session if it is guarded, and says in the title what it was given. Four seconds of silence: what is heard is counted once a second.
const RESOLVER: &str = r#"
read -r request
title=plain
case "$request" in *session*) title=session;; esac
case "$request" in *handed=1*) title=again;; esac
case "$request" in *aaaaaaaaaaa*) [ $title = plain ] && echo '{"unplayable":"Not for everybody."}' && exit;; esac
printf '{"url":"%s/song?x=1","mimeType":"audio/wav","itag":251,"contentLength":352844,"durationMs":4000,"bitrate":1,"title":"%s","cookies":["handed=1; Domain=youtube.com"]}' "$ORIGIN" $title
"#;

async fn put(server: &MockServer, name: &str, files: &[(&str, &str)]) -> Value {
    let mut archive = tar::Builder::new(GzEncoder::new(vec![], Compression::fast()));
    for (name, text) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(text.len() as u64);
        header.set_mode(0o755);
        archive.append_data(&mut header, name, text.as_bytes()).unwrap();
    }
    let bytes = archive.into_inner().unwrap().finish().unwrap();
    let sha256: String = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    let size = bytes.len();
    Mock::given(path(format!("/{name}"))).respond_with(ResponseTemplate::new(200).set_body_bytes(bytes)).mount(server).await;
    json!({ "url": format!("{}/{name}", server.uri()), "sha256": sha256, "size": size, "program": "tool" })
}
/// Silence, in the parts that are asked for.
struct Silence;
impl Respond for Silence {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut wav = b"RIFF\x44\x62\x05\x00WAVEfmt \x10\x00\x00\x00\x01\x00\x01\x00\x44\xac\x00\x00\x88\x58\x01\x00\x02\x00\x10\x00data\x20\x62\x05\x00".to_vec();
        wav.resize(352844, 0);
        let range = request.url.query_pairs().find(|(name, _)| name == "range").unwrap().1.into_owned();
        let (from, to) = range.split_once('-').unwrap();
        ResponseTemplate::new(200).set_body_bytes(wav[from.parse().unwrap()..=to.parse().unwrap()].to_vec())
    }
}

pub struct Google {
    answers: Answers,
    server: MockServer,
    /// Where the window finds what it has to say.
    folder: TempDir,
}
impl Google {
    pub async fn start() -> Self {
        let (answers, server, folder) = (Answers::default(), MockServer::start().await, tempfile::tempdir().expect("a folder"));
        // The window: says whatever the test wrote down
        let answer = folder.path().join("answer");
        std::fs::write(&answer, r#"{"cancelled":true}"#).unwrap();
        let platform = format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS);
        let tool = put(&server, "tool.tar.gz", &[("tool", "#!/bin/sh\nexec sh ./run\n")]).await;
        let window = put(&server, "window.tar.gz", &[("tool", "#!/bin/sh\nexec sh ./run\n")]).await;
        let web = put(&server, "web.tar.gz", &[("run", RESOLVER)]).await;
        let helper =
            put(&server, "helper.tar.gz", &[("run", &format!("while [ ! -s '{0}' ]; do sleep 0.05; done; cat '{0}'", answer.display()))])
                .await;
        let environment = json!({ "PATH": "/usr/bin:/bin", "ORIGIN": server.uri() });
        let manifest = json!({
            "trial": { "videoId": OPEN },
            "tools": [{ "id": "tool", "name": "Tool", "purpose": "", "version": "1", "downloads": { &platform: tool } }],
            "resolvers": [{
                "id": "web", "name": "Web", "purpose": "", "version": "1", "archive": web, "tool": "tool", "accepts": ["session"],
                "environment": environment, "prepare": [], "run": [],
            }],
            "optional_tools": [{ "id": "window", "name": "Window", "purpose": "", "version": "1", "downloads": { &platform: window } }],
            "helpers": [{ "id": "google-login", "name": "Sign-in", "purpose": "", "version": "1", "archive": helper, "tool": "window", "run": [] }],
        });
        Mock::given(path("/manifest")).respond_with(ResponseTemplate::new(200).set_body_json(manifest)).mount(&server).await;
        Mock::given(path("/song")).respond_with(Silence).mount(&server).await;
        Mock::given(any()).respond_with(answers.clone()).with_priority(100).mount(&server).await;
        Self { answers, server, folder }
    }
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.answers.0.lock().unwrap()
    }
    /// Of YouTube Music.
    pub fn address(&self) -> String {
        self.server.uri()
    }
    pub fn renewal(&self) -> String {
        format!("{}/renew", self.server.uri())
    }
    /// The list of components.
    pub fn components(&self) -> String {
        format!("{}/manifest", self.server.uri())
    }
    /// What the window will hand over: a login with this number.
    pub fn hand_over(&self, number: &str) {
        self.state().sessions.push(number.into());
        let cookie = |name: &str, value: &str| json!({ "name": name, "value": value, "domain": "127.0.0.1", "path": "/", "expires": null });
        let login = json!({
            "cookies": [cookie("SAPISID", SECRET), cookie("__Secure-3PAPISID", SECRET), cookie("LOGIN_INFO", number)], "agent": "Browser/1",
        });
        self.answer(&login.to_string());
    }
    /// What it will say. Empty: it stays open.
    pub fn answer(&self, answer: &str) {
        std::fs::write(self.folder.path().join("answer"), answer).unwrap();
    }
}
