//! Being signed in: whose requests are, how that is proven, and how it lasts. Everything about renewing a login is in here, since
//! nobody knows yet how well it works.
use std::{
    fmt,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use reqwest::{
    Client, StatusCode, Url,
    header::{self, HeaderMap},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha1::{Digest, Sha1};

use super::{USER_AGENT, session::Identity};

pub(super) const RENEWAL: &str = "https://accounts.youtube.com/RotateCookies";
/// What a browser sends there: it knows nothing yet about which ones are old.
const NOTHING_KNOWN: &str = r#"[000,"-0000000000000000000"]"#;
/// Seconds after which cookies are renewed before the next request. A browser does so every 10 minutes while it is open.
const FRESH: i64 = 20 * 60;
/// Seconds between tries that failed.
const PATIENCE: i64 = 60;

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(i64::MAX))
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// Without a dot in front. It counts for everything below it too.
    pub domain: String,
    #[serde(default = "root")]
    pub path: String,
    /// In seconds since 1970. Without it, it would end with the browser.
    #[serde(default)]
    pub expires: Option<i64>,
    /// When it came, likewise.
    #[serde(default = "now")]
    pub since: i64,
}
fn root() -> String {
    "/".into()
}
/// Values are never written down.
impl fmt::Debug for Cookie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} for {}", self.name, self.domain)
    }
}
impl Cookie {
    fn is_for(&self, host: &str, path: &str) -> bool {
        let below = host.strip_suffix(&self.domain).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
        below && path.starts_with(self.path.trim_end_matches('/'))
    }
    /// `None` if it isn't one, or is for others than who sent it.
    fn parse(line: &str, from: &Url) -> Option<Self> {
        let host = from.host_str()?;
        let parsed = cookie::Cookie::parse(line).ok()?;
        let expires = match (parsed.max_age(), parsed.expires_datetime()) {
            (Some(age), _) => Some(now().saturating_add(age.whole_seconds())),
            (None, at) => at.map(|at| at.unix_timestamp()),
        };
        let cookie = Self {
            name: parsed.name().into(),
            value: parsed.value().into(),
            domain: parsed.domain().unwrap_or(host).trim_start_matches('.').to_lowercase(),
            path: parsed.path().filter(|path| path.starts_with('/')).unwrap_or("/").into(),
            expires,
            since: now(),
        };
        // `com` would be for everybody
        (cookie.is_for(host, &cookie.path) && (cookie.domain == host || cookie.domain.contains('.'))).then_some(cookie)
    }
    fn is_over(&self) -> bool {
        self.expires.is_some_and(|at| at <= now())
    }
}

/// One of those that belong to a login. Each has a library of its own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Channel {
    /// None for the first one of a login.
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub handle: String,
    #[serde(default)]
    pub photo: Option<String>,
}
impl Channel {
    /// Of an answer that lists them.
    pub(super) fn all(answer: &Value) -> Vec<Self> {
        let mut found = vec![];
        Self::collect(answer, &mut found);
        found
    }
    /// Who is signed in, of the answer for the account's menu.
    pub(super) fn of_menu(answer: &Value) -> Option<Self> {
        match answer {
            Value::Array(items) => items.iter().find_map(Self::of_menu),
            Value::Object(fields) => match fields.get("activeAccountHeaderRenderer") {
                Some(header) => Self::read(header),
                None => fields.values().find_map(Self::of_menu),
            },
            _ => None,
        }
    }
    fn collect(node: &Value, found: &mut Vec<Self>) {
        match node {
            Value::Array(items) => items.iter().for_each(|item| Self::collect(item, found)),
            Value::Object(fields) => {
                for (name, value) in fields {
                    match (name.as_str(), Self::read(value)) {
                        ("accountItem" | "accountItemRenderer", Some(channel)) => found.push(channel),
                        _ => Self::collect(value, found),
                    }
                }
            }
            _ => {}
        }
    }
    fn read(item: &Value) -> Option<Self> {
        let text = |name: &str| {
            let text = item.get(name)?;
            let runs = || Some(text.get("runs")?.as_array()?.iter().filter_map(|run| run["text"].as_str()).collect());
            text["simpleText"].as_str().map(str::to_owned).or_else(runs)
        };
        // Without a channel there still is a library
        if item["isDisabled"] == true {
            return None;
        }
        let tokens = item.pointer("/serviceEndpoint/selectActiveIdentityEndpoint/supportedTokens").and_then(Value::as_array);
        let id = tokens.into_iter().flatten().find_map(|token| token.pointer("/pageIdToken/pageId")?.as_str());
        let photo = item.pointer("/accountPhoto/thumbnails").and_then(Value::as_array).and_then(|all| all.last()?["url"].as_str());
        Some(Self {
            id: id.map(Into::into),
            name: text("accountName")?,
            handle: text("channelHandle").unwrap_or_default(),
            photo: photo.map(Into::into),
        })
    }
}

/// The address of a photo says how large it is: `…=s88-c-k`.
pub(super) fn enlarged(photo: &str) -> String {
    let Some((start, rest)) = photo.rsplit_once("=s") else { return photo.into() };
    let end = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    if end.len() == rest.len() { photo.into() } else { format!("{start}=s256{end}") }
}

/// Whoever has this is the listener, as far as Google knows.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Login {
    pub cookies: Vec<Cookie>,
    /// Which browser it was made with. It goes on as that one.
    #[serde(default = "agent")]
    pub agent: String,
    #[serde(default)]
    pub channel: Channel,
    /// When its cookies were renewed, in seconds since 1970.
    #[serde(default)]
    pub renewed: i64,
}
fn agent() -> String {
    USER_AGENT.into()
}
impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Login").field("channel", &self.channel).finish_non_exhaustive()
    }
}
impl Login {
    fn cookie(&self, name: &str) -> Option<&str> {
        self.cookies.iter().find(|cookie| cookie.name == name && !cookie.is_over()).map(|cookie| cookie.value.as_str())
    }
    /// Those that YouTube has only for who is signed in.
    pub fn is_complete(&self) -> bool {
        ["SAPISID", "__Secure-3PAPISID"].iter().any(|name| self.cookie(name).is_some())
    }
    fn cookies_for(&self, url: &Url) -> String {
        let host = url.host_str().unwrap_or_default();
        let fit = self.cookies.iter().filter(|cookie| !cookie.is_over() && cookie.is_for(host, url.path()));
        fit.map(|cookie| format!("{}={}", cookie.name, cookie.value)).collect::<Vec<_>>().join("; ")
    }
    /// Takes over what an answer sets, and says what that was.
    fn take(&mut self, headers: &HeaderMap, from: &Url) -> Vec<String> {
        let mut changed = vec![];
        for new in headers.get_all(header::SET_COOKIE).iter().filter_map(|line| Cookie::parse(line.to_str().ok()?, from)) {
            let same = |old: &Cookie| (&old.name, &old.domain, &old.path) == (&new.name, &new.domain, &new.path);
            let old = self.cookies.iter().position(same).map(|at| self.cookies.remove(at));
            let is_new = old.map_or(!new.is_over(), |old| old.value != new.value);
            if is_new {
                changed.push(new.name.clone());
            }
            if !new.is_over() {
                self.cookies.push(new);
            }
        }
        changed
    }
    /// What the web client proves with that it can read its own cookies.
    fn authorization(&self, origin: &str, user: Option<&str>, at: i64) -> Option<String> {
        let third = self.cookie("__Secure-3PAPISID");
        let proofs = [
            ("SAPISIDHASH", self.cookie("SAPISID").or(third)),
            ("SAPISID1PHASH", self.cookie("__Secure-1PAPISID")),
            ("SAPISID3PHASH", third),
        ];
        let proofs = proofs.into_iter().filter_map(|(scheme, cookie)| {
            let cookie = cookie?;
            let hashed = match user {
                Some(user) => format!("{user} {at} {cookie} {origin}"),
                None => format!("{at} {cookie} {origin}"),
            };
            let hash: String = Sha1::digest(hashed).iter().map(|byte| format!("{byte:02x}")).collect();
            Some(format!("{scheme} {at}_{hash}{}", if user.is_some() { "_u" } else { "" }))
        });
        let proofs: Vec<_> = proofs.collect();
        (!proofs.is_empty()).then(|| proofs.join(" "))
    }
}

/// Told whenever the login changed, so that the new one outlasts this process.
pub type Keep = Arc<dyn Fn(&Login) + Send + Sync>;

pub(super) struct Account {
    login: Mutex<Login>,
    keep: Keep,
    renewal: Url,
    /// When renewing was tried last. Held meanwhile.
    tried: tokio::sync::Mutex<i64>,
    ended: AtomicBool,
}
impl Account {
    pub fn new(login: Login, keep: Keep, renewal: &str) -> Self {
        let renewal = renewal.parse().expect("the address of the renewal is one");
        Self { login: Mutex::new(login), keep, renewal, tried: Default::default(), ended: AtomicBool::default() }
    }
    fn login(&self) -> MutexGuard<'_, Login> {
        self.login.lock().unwrap_or_else(PoisonError::into_inner)
    }
    pub fn now(&self) -> Login {
        self.login().clone()
    }
    pub fn agent(&self) -> String {
        self.login().agent.clone()
    }
    pub fn channel(&self) -> Option<String> {
        self.login().channel.id.clone()
    }
    pub fn has_ended(&self) -> bool {
        self.ended.load(SeqCst)
    }
    pub fn set_ended(&self, ended: bool) {
        if self.ended.swap(ended, SeqCst) != ended && ended {
            tracing::warn!("The sign-in is over. {}", self.ages());
        }
    }

    pub fn cookies_for(&self, url: &Url) -> String {
        self.login().cookies_for(url)
    }
    pub fn authorization(&self, origin: &str, identity: &Identity) -> Option<String> {
        self.login().authorization(origin, identity.user.as_deref(), now())
    }
    pub fn take(&self, headers: &HeaderMap, from: &Url) {
        let mut login = self.login();
        let changed = login.take(headers, from);
        if !changed.is_empty() {
            // Those that a renewal is about. The others change with every answer
            if changed.iter().any(|name| name.ends_with("PSIDTS")) {
                tracing::info!("New cookies from {}: {}", from.path(), changed.join(", "));
            }
            (self.keep)(&login);
        }
    }

    /// Has Google hand out new cookies in place of old ones. Quick if there is nothing to do. `now`: whether they look old or not.
    pub async fn renew(&self, http: &Client, why: &str, at_once: bool) {
        let mut tried = self.tried.lock().await;
        let at = now();
        let old = at - self.login().renewed >= FRESH;
        // Requests that waited for the same renewal need no other
        if !(old || at_once) || at - *tried < PATIENCE {
            return;
        }
        *tried = at;
        let ages = self.ages();
        let request = http
            .post(self.renewal.clone())
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ORIGIN, self.renewal.origin().ascii_serialization())
            .header(header::USER_AGENT, self.agent())
            .header(header::COOKIE, self.cookies_for(&self.renewal))
            .body(NOTHING_KNOWN);
        match request.send().await {
            Ok(answer) => {
                let status = answer.status();
                self.take(answer.headers(), &self.renewal);
                if status.is_success() {
                    let mut login = self.login();
                    login.renewed = at;
                    (self.keep)(&login);
                }
                tracing::info!("Renewed the sign-in ({why}): {}. Before: {ages}", status.as_u16());
                // It is over for good. Anything else may pass
                if status == StatusCode::UNAUTHORIZED {
                    self.set_ended(true);
                }
            }
            Err(error) => tracing::warn!("Renewing the sign-in ({why}): {}", error.without_url()),
        }
    }
    /// What it is like after a while without use.
    pub fn report(&self) {
        tracing::info!("A sign-in is opened, renewed {} min ago. {}", (now() - self.now().renewed) / 60, self.ages());
    }
    /// How old those cookies are that change, in minutes.
    fn ages(&self) -> String {
        let login = self.login();
        let changing = login.cookies.iter().filter(|cookie| cookie.name.ends_with("PSIDTS") || cookie.name.ends_with("PSIDCC"));
        let ages: Vec<_> = changing.map(|cookie| format!("{} {} min", cookie.name, (now() - cookie.since) / 60)).collect();
        if ages.is_empty() { "no changing cookies".into() } else { ages.join(", ") }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn cookie(name: &str, value: &str, domain: &str) -> Cookie {
        Cookie { name: name.into(), value: value.into(), domain: domain.into(), path: "/".into(), expires: None, since: 0 }
    }
    fn login(cookies: Vec<Cookie>) -> Login {
        Login { cookies, agent: "Browser".into(), channel: Channel::default(), renewed: 0 }
    }

    #[test]
    fn cookies_go_only_where_they_belong() {
        let login = login(vec![cookie("a", "1", "youtube.com"), cookie("b", "2", "accounts.youtube.com"), cookie("c", "3", "google.com")]);
        let sent = |url: &str| login.cookies_for(&url.parse().unwrap());
        assert_eq!(sent("https://music.youtube.com/x"), "a=1");
        assert_eq!(sent("https://accounts.youtube.com/"), "a=1; b=2");
        assert_eq!(sent("https://notyoutube.com/"), "");
        assert_eq!(sent("https://youtube.com.example/"), "");
        assert!(!format!("{:?} {login:?}", login.cookies).contains("\"1\""));
    }

    #[test]
    fn answers_replace_and_remove_cookies() {
        let mut login = login(vec![cookie("a", "1", "youtube.com"), cookie("b", "2", "youtube.com")]);
        let from = "https://music.youtube.com/".parse().unwrap();
        let mut headers = HeaderMap::new();
        for line in [
            "a=9; Domain=.youtube.com; Path=/; Secure; HttpOnly; Max-Age=100",
            "b=EXPIRED; Domain=.youtube.com; Path=/; Expires=Mon, 01-Jan-1990 00:00:00 GMT",
            "evil=1; Domain=google.com",
            "wide=1; Domain=com",
            "own=5",
        ] {
            headers.append(header::SET_COOKIE, line.parse().unwrap());
        }
        assert_eq!(login.take(&headers, &from), ["a", "b", "own"]);
        assert_eq!(login.cookies_for(&from), "a=9; own=5");
        assert_eq!(login.cookies_for(&"https://www.youtube.com/".parse().unwrap()), "a=9");
        assert!(login.take(&headers, &from).is_empty(), "the same again is no change");
    }

    #[test]
    fn the_proof_is_what_the_site_computes() {
        let login = login(vec![cookie("SAPISID", "abc/def", "youtube.com")]);
        assert!(login.is_complete());
        // Of `sha1sum`
        let proof = login.authorization("https://music.youtube.com", None, 1_700_000_000).unwrap();
        assert_eq!(proof, format!("SAPISIDHASH 1700000000_{}", SUM));
        let with_user = login.authorization("https://music.youtube.com", Some("42"), 1_700_000_000).unwrap();
        assert!(with_user.ends_with("_u") && with_user != proof);
    }
    const SUM: &str = "523b01f033dd8ed738175261f406736fe239c73d";

    #[test]
    fn channels_are_found_with_their_ids() {
        let item = |name: &str, token: Value, more: Value| {
            let mut item = json!({
                "accountName": { "simpleText": name }, "channelHandle": { "runs": [{ "text": "@" }, { "text": name }] },
                "accountPhoto": { "thumbnails": [{ "url": "small" }, { "url": "large" }] },
                "serviceEndpoint": { "selectActiveIdentityEndpoint": { "supportedTokens": [{ "accountStateToken": {} }, token] } },
            });
            item.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            json!({ "accountItem": item })
        };
        let answer = json!({ "contents": [{ "accountSectionListRenderer": { "contents": [{ "accountItemSectionRenderer": { "contents": [
            item("Me", json!({}), json!({ "hasChannel": false })),
            item("Band", json!({ "pageIdToken": { "pageId": "123" } }), json!({})),
            item("Off", json!({}), json!({ "isDisabled": true })),
        ] } }] } }] });
        let channel = |id: Option<&str>, name: &str| Channel {
            id: id.map(Into::into),
            name: name.into(),
            handle: format!("@{name}"),
            photo: Some("large".into()),
        };
        assert_eq!(Channel::all(&answer), [channel(None, "Me"), channel(Some("123"), "Band")]);
    }

    #[test]
    fn photos_come_in_any_size() {
        assert_eq!(enlarged("https://a.example/x=s88-c-k"), "https://a.example/x=s256-c-k");
        assert_eq!(enlarged("https://a.example/x=s88"), "https://a.example/x=s256");
        assert_eq!(enlarged("https://a.example/x=small"), "https://a.example/x=small");
        assert_eq!(enlarged("https://a.example/x"), "https://a.example/x");
    }
}
