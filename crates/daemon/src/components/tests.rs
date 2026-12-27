//! With shell scripts in place of the real tool and resolvers.
use std::io::Write;

use flate2::{Compression, write::GzEncoder};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, path, query_param},
};

use avocado_innertube::server::Video;

use super::*;
use crate::{
    shelf::CacheFiles,
    songs::{SongError, Songs},
};

/// Answers with a song of 10 bytes on the test's server.
const FINDS: &str = r#"printf '{"url":"%s/song?x=1","mimeType":"audio/webm","itag":251,"contentLength":10,"durationMs":201581,"bitrate":1,"headers":{"x-key":"secret"}}' "$ORIGIN""#;
const FAILS: &str = "echo 'no luck' >&2; exit 1";

struct Site {
    server: MockServer,
    home: TempDir,
}
impl Site {
    async fn new() -> Self {
        let site = Self { server: MockServer::start().await, home: tempfile::tempdir().unwrap() };
        let song = Mock::given(path("/song")).and(query_param("range", "0-9")).and(header("x-key", "secret"));
        song.respond_with(ResponseTemplate::new(200).set_body_bytes(*b"0123456789")).mount(&site.server).await;
        site
    }
    async fn put(&self, name: &str, files: &[(&str, &str)]) -> Value {
        let mut archive = tar::Builder::new(GzEncoder::new(vec![], Compression::fast()));
        for (name, text) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(text.len() as u64);
            header.set_mode(0o644);
            archive.append_data(&mut header, name, text.as_bytes()).unwrap();
        }
        let bytes = archive.into_inner().unwrap().finish().unwrap();
        let sha256: String = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect();
        let size = bytes.len();
        Mock::given(path(format!("/{name}"))).respond_with(ResponseTemplate::new(200).set_body_bytes(bytes)).mount(&self.server).await;
        json!({ "url": format!("{}/{name}", self.server.uri()), "sha256": sha256, "size": size, "program": "bin/tool" })
    }
    /// Publishes a tool, and resolvers by their id, version and script. Replaces what was published before.
    async fn publish(&self, resolvers: &[(&str, &str, &str)]) {
        let tool = self.put("tool.tar.gz", &[("bin/tool", "#!/bin/sh\nexec sh \"./$1\"\n")]).await;
        let platform = format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS);
        let mut listed = vec![];
        for (id, version, script) in resolvers {
            let archive =
                self.put(&format!("{id}-{version}.tar.gz"), &[("prepare", "echo ready > \"$DATA/prepared\""), ("run", script)]).await;
            listed.push(json!({
                "id": id, "name": id, "purpose": "", "version": version, "archive": archive, "tool": "tool", "accepts": ["allowed"],
                "environment": { "PATH": "/usr/bin:/bin", "ORIGIN": self.server.uri(), "DATA": "{data}", "SHARED": "{shared}" },
                "prepare": ["prepare"], "run": ["run"],
            }));
        }
        self.list(json!({
            "trial": { "videoId": "trial" }, "resolvers": listed,
            "tools": [{ "id": "tool", "name": "Tool", "purpose": "", "version": "1", "downloads": { platform: tool } }],
        }))
        .await;
    }
    async fn list(&self, manifest: Value) {
        // The newest wins
        let priority = 200 - self.server.received_requests().await.unwrap().len().min(190) as u8;
        let answer = ResponseTemplate::new(200).set_body_json(manifest);
        Mock::given(path("/manifest")).respond_with(answer).with_priority(priority).mount(&self.server).await;
    }
    fn open(&self) -> Components {
        Components::open(self.home.path().join("components"), Some(format!("{}/manifest", self.server.uri())))
    }
    fn files(&self) -> Arc<CacheFiles> {
        Arc::new(CacheFiles::new(self.home.path().join("cache")))
    }
    async fn manifest_requests(&self) -> usize {
        self.server.received_requests().await.unwrap().iter().filter(|request| request.url.path() == "/manifest").count()
    }
}
fn component(components: &Components, id: &str) -> Component {
    components.state().borrow().components.iter().find(|it| it.id == id).unwrap().clone()
}

#[tokio::test]
async fn a_song_waits_for_the_first_installation() {
    let site = Site::new().await;
    site.publish(&[("web", "1", FINDS)]).await;
    let components = site.open();
    components.start();
    assert!(components.state().borrow().getting_ready);
    let songs = Songs::new(components.clone(), None, site.files());
    let song = songs.get("song").await.ok().unwrap();
    assert_eq!(song.audio.read(3, 4).unwrap()[..], *b"3456");
    let format = &song.player_response["streamingData"]["adaptiveFormats"][0];
    assert_eq!((format["itag"].as_u64(), format["approxDurationMs"].as_str()), (Some(251), Some("201581")));
    assert_eq!(song.player_response["videoDetails"]["lengthSeconds"], "202");
    // The same again, without looking for it
    assert!(Arc::ptr_eq(&song, &songs.get("song").await.ok().unwrap()));

    let state = components.state().borrow().clone();
    assert!(!state.getting_ready && state.checked.is_some());
    assert_eq!(state.components.iter().map(|it| it.id.as_str()).collect::<Vec<_>>(), ["web", "tool"]);
    let web = component(&components, "web");
    assert_eq!((web.version.as_deref(), web.state), (Some("1"), ComponentState::Ready));
    assert!(web.size.unwrap() > 0);
    assert!(site.home.path().join("components/web/1_0/data/prepared").exists());
}

#[tokio::test]
async fn a_video_is_found_again_when_its_address_expired() {
    const FINDS_BOTH: &str = r#"printf '{"url":"%s/song?x=1","mimeType":"audio/webm","itag":251,"contentLength":10,"durationMs":1,"bitrate":1,"headers":{"x-key":"secret"},"video":{"url":"%s/film?x=1","contentLength":10,"width":1280,"height":720,"itag":136}}' "$ORIGIN" "$ORIGIN""#;
    let site = Site::new().await;
    site.publish(&[("web", "1", FINDS_BOTH)]).await;
    let part = || Mock::given(path("/film")).and(query_param("range", "0-9")).and(header("x-key", "secret"));
    part().respond_with(ResponseTemplate::new(403)).up_to_n_times(1).with_priority(1).mount(&site.server).await;
    part().respond_with(ResponseTemplate::new(200).set_body_bytes(*b"0123456789")).mount(&site.server).await;
    let components = site.open();
    components.update(None).await;
    let songs = Songs::new(components, None, site.files());
    assert_eq!(songs.video("song").await, None);
    let first = songs.get("song").await.ok().unwrap();
    assert_eq!(songs.video("song").await, Some(Video { len: 10, width: 1280, height: 720 }));
    assert_eq!(songs.film("song").await.unwrap().read(4, 4).unwrap()[..], *b"4567");
    // The sound doesn't have to be downloaded again for that
    assert!(Arc::ptr_eq(&first, &songs.get("song").await.ok().unwrap()));
}

#[tokio::test]
async fn a_given_tool_is_used_instead_of_a_download() {
    let site = Site::new().await;
    site.publish(&[("web", "1", FINDS)]).await;
    let give = |name: &str| {
        let program = site.home.path().join(name);
        fs::write(&program, "#!/bin/sh\nexec sh \"./$1\"\n").unwrap();
        fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        Given::from([("tool".to_owned(), GivenTool { version: name.into(), program: program.to_string_lossy().into_owned() })])
    };
    let open = |given| Components::with(site.home.path().join("components"), Some(format!("{}/manifest", site.server.uri())), given);
    let finds = async |components: &Components| {
        components.update(None).await;
        let songs = Songs::new(components.clone(), None, site.files());
        assert!(songs.get("song").await.is_ok());
        component(components, "tool")
    };
    let downloads = async || site.server.received_requests().await.unwrap().iter().filter(|it| it.url.path() == "/tool.tar.gz").count();

    let tool = finds(&open(give("first"))).await;
    assert_eq!((tool.version.as_deref(), tool.size, tool.is_given), (Some("first"), None, true));
    // The next package brings another, and the old one is gone
    fs::remove_file(site.home.path().join("first")).unwrap();
    let components = open(give("second"));
    assert_eq!(component(&components, "tool").version.as_deref(), Some("second"));
    assert_eq!(finds(&components).await.previous, None);
    assert_eq!(downloads().await, 0);

    // Another build of Avocado brings none, and the other way round
    let tool = finds(&open(Given::new())).await;
    assert_eq!((tool.version.as_deref(), tool.is_given, downloads().await), (Some("1"), false, 1));
    assert!(site.home.path().join("components/tool/1_0").exists());
    assert!(finds(&open(give("third"))).await.is_given);
    assert!(!site.home.path().join("components/tool/1_0").exists());
}

#[tokio::test]
async fn an_update_is_tried_first_and_can_be_undone() {
    let site = Site::new().await;
    site.publish(&[("web", "1", FINDS)]).await;
    let components = site.open();
    components.update(None).await;
    let version = || component(&components, "web").version.unwrap();

    site.publish(&[("web", "2", FAILS)]).await;
    components.update(None).await;
    assert_eq!(version(), "1");
    let ComponentState::Failed(reason) = component(&components, "web").state else { panic!("it should have failed") };
    assert_eq!(reason, "The update doesn’t find songs, so the old version stays: no luck");
    assert!(!site.home.path().join("components/web/2_0").exists());

    site.publish(&[("web", "3", FINDS)]).await;
    components.update(None).await;
    assert_eq!((version().as_str(), component(&components, "web").previous.as_deref()), ("3", Some("1")));

    let go_back = async || {
        let before = version();
        components.obey(ComponentsCommand::GoBack("web".into()));
        components
            .state()
            .wait_for(|state| state.components.iter().any(|it| it.id == "web" && it.version.as_ref() != Some(&before)))
            .await
            .unwrap();
    };
    go_back().await;
    assert_eq!(version(), "1");
    // Not put back by itself, only on request
    components.update(None).await;
    assert_eq!(version(), "1");
    components.update(Some("web".into())).await;
    assert_eq!(version(), "3");
    go_back().await;
    go_back().await;
    assert_eq!(version(), "3");

    // Kept over a restart, together with only one older version
    site.publish(&[("web", "4", FINDS)]).await;
    components.update(None).await;
    let reopened = site.open();
    assert_eq!(component(&reopened, "web").version.as_deref(), Some("4"));
    let folders = fs::read_dir(site.home.path().join("components/web")).unwrap();
    let mut folders: Vec<_> = folders.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    folders.sort();
    assert_eq!(folders.iter().map(|name| &name[..1]).collect::<Vec<_>>(), ["3", "4", "s"]);

    // No longer published, and what replaces it can't be had yet
    site.list(json!({
        "trial": { "videoId": "trial" },
        "resolvers": [{
            "id": "other", "name": "other", "purpose": "", "version": "1", "tool": "tool", "environment": {}, "prepare": [], "run": [],
            "archive": { "url": format!("{}/nowhere", site.server.uri()), "sha256": "", "size": 1 },
        }],
        "tools": [{ "id": "tool", "name": "Tool", "purpose": "", "version": "1", "downloads": {} }],
    }))
    .await;
    components.update(None).await;
    assert_eq!(components.resolvers().await.unwrap()[0].id, "web");
    site.publish(&[("other", "1", FINDS)]).await;
    components.update(None).await;
    assert!(components.state().borrow().components.iter().all(|it| it.id != "web"));
    assert!(!site.home.path().join("components/web").exists());
}

#[tokio::test]
async fn what_is_damaged_or_missing_is_not_installed() {
    let site = Site::new().await;
    site.publish(&[("web", "1", FINDS)]).await;
    // Something else at the same address
    let other = ResponseTemplate::new(200).set_body_bytes(vec![0; 10]);
    Mock::given(path("/web-1.tar.gz")).respond_with(other).with_priority(1).up_to_n_times(1).mount(&site.server).await;
    let components = site.open();
    components.update(None).await;
    let web = component(&components, "web");
    assert_eq!(web.version, None);
    assert!(matches!(&web.state, ComponentState::Failed(reason) if reason.contains("checksum")), "{:?}", web.state);
    // A song tries again
    assert_eq!(components.resolvers().await.unwrap().len(), 1);

    let site = Site::new().await;
    let components = site.open();
    components.start();
    assert!(components.resolvers().await.is_err());
    assert!(components.state().borrow().problem.is_some());
    // Names that would lead elsewhere
    let mut manifest =
        json!({ "trial": {}, "resolvers": [], "tools": [{ "id": "a", "name": "", "purpose": "", "version": "1", "downloads": {} }] });
    let is_sound = |manifest: &Value| serde_json::from_value::<Manifest>(manifest.clone()).unwrap().is_sound();
    assert!(is_sound(&manifest));
    for id in ["..", "a/b", "", "/etc"] {
        manifest["tools"][0]["id"] = id.into();
        assert!(!is_sound(&manifest), "{id}");
    }
}

#[tokio::test]
async fn nothing_is_asked_for_when_updates_are_off_or_components_are_not_used() {
    let site = Site::new().await;
    site.publish(&[("web", "1", FINDS)]).await;
    let components = site.open();
    components.update(None).await;
    components.obey(ComponentsCommand::SetAutomatic(false));
    let reopened = site.open();
    assert!(!reopened.state().borrow().automatic);
    reopened.start();
    let unused = Components::open(site.home.path().join("unused"), None);
    unused.start();
    unused.obey(ComponentsCommand::Check);
    assert!(unused.resolvers().await.is_err());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(site.manifest_requests().await, 1);
    assert!(!unused.state().borrow().used);
}

#[tokio::test]
async fn the_next_resolver_is_asked_when_one_fails() {
    let elsewhere = FINDS.replace("/song?", "/nowhere?");
    for first in [FAILS, "echo nonsense", &elsewhere] {
        let site = Site::new().await;
        site.publish(&[("web", "1", first), ("other", "1", FINDS)]).await;
        let components = site.open();
        assert!(Songs::new(components.clone(), None, site.files()).get("song").await.is_ok(), "{first}");
        // Which doesn't go unnoticed
        assert!(matches!(component(&components, "web").state, ComponentState::Failed(_)), "{first}");
        let resolver = components.resolvers().await.unwrap().remove(0);
        components.report(&resolver, None);
        assert_eq!(component(&components, "web").state, ComponentState::Ready);
    }
    let site = Site::new().await;
    site.publish(&[("web", "1", r#"echo '{"unplayable":"Not here."}'"#), ("other", "1", FINDS)]).await;
    assert_eq!(Songs::new(site.open(), None, site.files()).get("song").await.err(), Some(SongError::Refused("Not here.".into())));
    let site = Site::new().await;
    site.publish(&[("web", "1", FAILS)]).await;
    assert!(matches!(Songs::new(site.open(), None, site.files()).get("song").await.err(), Some(SongError::NotFound(_))));
}

#[tokio::test]
async fn a_resolver_sees_only_what_it_may() {
    let site = Site::new().await;
    site.publish(&[("web", "1", "{ cat; echo; env; } > \"$SHARED/seen\"; echo '{\"unplayable\":\"\"}'")]).await;
    let components = site.open();
    let resolver = components.resolvers().await.unwrap().remove(0);
    let mut request = request("song");
    request.insert("allowed".into(), 1.into());
    request.insert("session".into(), "secret".into());
    resolver.ask(&request).await.unwrap();
    let seen = fs::read_to_string(site.home.path().join("components/web/shared/seen")).unwrap();
    assert_eq!(seen.lines().next(), Some(r#"{"videoId":"song","allowed":1}"#));
    assert!(!seen.contains("CARGO") && !seen.contains("HOME="), "{seen}");
}

#[tokio::test]
async fn whoever_takes_too_long_is_ended_with_all_it_started() {
    let home = tempfile::tempdir().unwrap();
    let mut script = fs::File::create(home.path().join("run")).unwrap();
    script.write_all(b"sleep 60 & echo $! > child; wait").unwrap();
    let environment = [("PATH".to_owned(), "/usr/bin:/bin".to_owned())].into();
    let program = Program { name: "slow".into(), path: "/bin/sh".into(), folder: home.path().into(), environment, only: None };
    let error = program.run(&["run".into()], "", Duration::from_millis(500)).await.unwrap_err();
    assert!(error.to_string().contains("longer"), "{error}");
    let child = fs::read_to_string(home.path().join("child")).unwrap();
    let ended = || !Path::new("/proc").join(child.trim()).join("fd").read_dir().is_ok_and(|mut fds| fds.next().is_some());
    for _ in 0..50 {
        if ended() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the child still runs");
}

#[tokio::test]
async fn a_helper_is_installed_when_it_is_needed() {
    let site = Site::new().await;
    let platform = format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS);
    let list = async |version: &str, script: &str| {
        let tool = site.put("tool.tar.gz", &[("bin/tool", "#!/bin/sh\nexec sh \"./$1\" \"$2\"\n")]).await;
        let window = site.put("window.tar.gz", &[("bin/tool", "#!/bin/sh\nexec sh \"./$1\" \"$2\"\n")]).await;
        let web = site.put("web.tar.gz", &[("prepare", ""), ("run", FINDS)]).await;
        let helper = site.put(&format!("sign-in-{version}.tar.gz"), &[("run", script)]).await;
        let environment = json!({ "PATH": "/usr/bin:/bin", "ORIGIN": site.server.uri() });
        let purpose = format!("As list {version} has it");
        let about = |id: &str, version: &str| json!({ "id": id, "name": id, "purpose": purpose, "version": version });
        let with = |mut about: Value, more: Value| {
            about.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            about
        };
        site.list(json!({
            "trial": { "videoId": "trial" },
            "tools": [with(about("tool", "1"), json!({ "downloads": { &platform: tool } }))],
            "resolvers": [with(about("web", "1"), json!({
                "archive": web, "tool": "tool", "environment": environment, "prepare": ["prepare"], "run": ["run"],
            }))],
            "optional_tools": [with(about("window", "1"), json!({ "downloads": { &platform: window } }))],
            "helpers": [with(about("sign-in", version), json!({ "archive": helper, "tool": "window", "run": ["run", "{temporary}"] }))],
        }))
        .await;
    };
    // It leaves something behind, and says something that is nobody's business
    let answers = |answer: &str| format!("echo x > \"$1/left\"; echo 'https://secret' >&2; echo '{answer}'");
    list("1", &answers(r#"{"cookies":1}"#)).await;
    let components = site.open();
    components.update(None).await;
    let ids = |components: &Components| components.state().borrow().components.iter().map(|it| it.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&components), ["web", "tool"], "nobody asked for more");
    assert_eq!(components.help("sign-in").await.unwrap(), json!({ "cookies": 1 }));
    assert_eq!(ids(&components), ["web", "tool", "window", "sign-in"]);
    assert!(!site.home.path().join("components/sign-in/temporary").exists());

    // Updates come with the next use, and not before
    list("2", "echo 'https://secret' >&2; echo 'avocado: Google is away' >&2; exit 1").await;
    components.update(None).await;
    assert_eq!(component(&components, "sign-in").version.as_deref(), Some("1"));
    let error = components.help("sign-in").await.unwrap_err();
    assert!(error.contains("Google is away") && !error.contains("secret"), "{error}");
    assert_eq!(component(&components, "sign-in").version.as_deref(), Some("2"));
    // Words change without a new version
    components.update(None).await;
    let window = component(&components, "window");
    assert_eq!((window.version.as_deref(), window.purpose.as_str()), (Some("1"), "As list 2 has it"));
    let dependencies = ["web", "sign-in", "tool", "window"].map(|id| component(&components, id).is_dependency);
    assert_eq!(dependencies, [false, false, true, true]);
    // After a restart, and without the site
    drop(components);
    let components = Components::open(site.home.path().join("components"), Some("http://127.0.0.1:9/manifest".into()));
    assert!(components.help("sign-in").await.unwrap_err().contains("Google is away"));
}
