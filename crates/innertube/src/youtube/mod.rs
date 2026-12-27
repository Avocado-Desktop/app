//! A client for the real API. Signed out, it has no cookies. Signed in, it is the listener's.
mod account;
mod api;
mod entities;
mod session;

use std::sync::Arc;
use std::time::Duration;

use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::OnceCell;

use account::Account;
pub use account::{Channel, Cookie, Keep, Login};
use api::{Api, ApiError};

use crate::{LyricsData, server::Reply};

const MUSIC: &str = "https://music.youtube.com";
/// A current desktop browser, since the API is asked as its web client.
pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:162.0) Gecko/20100101 Firefox/162.0";
const TIMEOUT: Duration = Duration::from_secs(15);

/// What ids of lyrics start with.
pub const LYRICS: &str = "MPLYt";
/// Everything that only reads. The rest needs an account.
const READS: &[&str] = &["guide", "browse", "search", "next", "music/get_search_suggestions", "music/get_queue", "share/get_share_panel"];
/// And what an account is for.
const WRITES: &[&str] = &[
    "like/like",
    "like/dislike",
    "like/removelike",
    "subscription/subscribe",
    "subscription/unsubscribe",
    "playlist/get_add_to_playlist",
    "playlist/create",
    "playlist/delete",
    "browse/edit_playlist",
    // Puts songs into the library, among others
    "feedback",
];
/// The page where an account is upgraded.
const UPGRADE: &str = "SPunlimited";
pub const SIGNED_OUT: &str = "You’re signed out. Sign in again in Settings → Profiles.";

/// What a component needs to act for the listener.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
    pub login: Login,
    pub visitor_data: String,
    /// Which of the logins, as the site counts them.
    pub index: String,
    pub user: Option<String>,
}

/// Clones share their connections and session.
#[derive(Clone)]
pub struct YouTube(Arc<Api>, Arc<OnceCell<bool>>);

impl YouTube {
    /// # Panics
    /// If the system offers no way to make TLS connections.
    #[expect(clippy::new_without_default, reason = "it can panic")]
    pub fn new() -> Self {
        Self::with_origin(MUSIC)
    }

    #[doc(hidden)]
    pub fn with_origin(music: &str) -> Self {
        Self(Arc::new(Api::new(http(), music.to_owned(), None)), Arc::default())
    }
    /// `keep` is told about every change, as cookies are only good for a while.
    ///
    /// # Panics
    /// If the system offers no way to make TLS connections.
    pub fn signed_in(login: Login, keep: Keep) -> Self {
        Self::signed_in_at(MUSIC, account::RENEWAL, login, keep)
    }
    #[doc(hidden)]
    pub fn signed_in_at(music: &str, renewal: &str, login: Login, keep: Keep) -> Self {
        let account = Account::new(login, keep, renewal);
        account.report();
        Self(Arc::new(Api::new(http(), music.to_owned(), Some(account))), Arc::default())
    }

    /// As it is now, since its cookies change.
    pub fn login(&self) -> Option<Login> {
        self.0.account().map(Account::now)
    }
    /// Whether requests as the listener are refused for good.
    pub fn has_ended(&self) -> bool {
        self.0.account().is_some_and(Account::has_ended)
    }
    /// All channels of the login. Errors are fit to be shown.
    pub async fn channels(&self) -> Result<Vec<Channel>, String> {
        let request = json!({
            "requestType": "ACCOUNTS_LIST_REQUEST_TYPE_CHANNEL_SWITCHER", "callCircumstance": "SWITCHING_USERS_FULL",
        });
        let request = request.as_object().cloned().unwrap_or_default();
        match self.0.post("account/accounts_list", request).await {
            Ok(answer) if answer.status.is_success() => {
                let all = Channel::all(&answer.json);
                if all.is_empty() {
                    tracing::warn!("The list of channels has another shape: {}", shape(&answer.json));
                    return Ok(vec![self.only_channel().await]);
                }
                Ok(all)
            }
            Err(ApiError::SignedOut) => Err("Google didn’t accept the sign-in.".into()),
            Ok(answer) => Err(format!("YouTube Music answered {}.", answer.status.as_u16())),
            Err(error) => {
                tracing::warn!("Listing channels: {error}");
                Err("YouTube Music could not be reached.".into())
            }
        }
    }
    /// When there is no list. Requests go to the account's first channel by themselves, so it needs little more than a name.
    async fn only_channel(&self) -> Channel {
        let menu = self.menu().await;
        let found = menu.as_ref().and_then(|menu| Channel::of_menu(&menu.json));
        if let (Some(menu), None) = (&menu, &found) {
            tracing::warn!("So has the menu: {}", shape(&menu.json));
        }
        found.unwrap_or_else(|| Channel { name: "YouTube Music".into(), ..Channel::default() })
    }
    async fn menu(&self) -> Option<api::Answer> {
        self.0.post("account/account_menu", Map::new()).await.ok().filter(|answer| answer.status.is_success())
    }
    /// The address of the picture that the channel has now, large enough for all places.
    pub async fn photo(&self) -> Option<String> {
        Some(account::enlarged(&Channel::of_menu(&self.menu().await?.json)?.photo?))
    }
    /// For a component. `None` without an account, or when it can't be used now.
    pub async fn access(&self) -> Option<Access> {
        let account = self.0.account().filter(|account| !account.has_ended())?;
        account.renew(self.0.http(), "a song", false).await;
        let session = self.0.session().await.ok()?;
        let identity = session.identity.clone()?;
        let visitor_data = session.visitor_data.clone();
        Some(Access { login: account.now(), visitor_data, index: identity.index, user: identity.user })
    }
    /// Whether the account pays for better sound. The site offers that to everybody else.
    pub async fn has_premium(&self) -> bool {
        fn offers(node: &Value) -> bool {
            match node {
                Value::Array(items) => items.iter().any(offers),
                Value::Object(fields) => fields.iter().any(|(name, value)| (name == "browseId" && value == UPGRADE) || offers(value)),
                _ => false,
            }
        }
        if self.0.account().is_none_or(Account::has_ended) {
            return false;
        }
        let ask = async {
            let answer = self.0.post("guide", Map::new()).await.map_err(|_| ())?;
            if answer.status.is_success() && answer.json.get("items").is_some() { Ok(!offers(&answer.json)) } else { Err(()) }
        };
        // Tried again another time if it can't be told now
        self.1.get_or_try_init(|| ask).await.copied().unwrap_or(false)
    }
    /// What a component was told to set, as in `Set-Cookie`.
    pub fn take_cookies(&self, lines: &[String]) {
        let (Some(account), Ok(from)) = (self.0.account(), Url::parse("https://www.youtube.com/")) else { return };
        let lines = lines.iter().filter_map(|line| Some((reqwest::header::SET_COOKIE, line.parse().ok()?)));
        account.take(&lines.collect(), &from);
    }
    /// What the site itself would offer of a song, for finding out what an account gets.
    #[doc(hidden)]
    pub async fn formats(&self, video_id: &str) -> Result<String, String> {
        let json = self.0.post("player", player_request(video_id)).await.map_err(|error| error.to_string())?.json;
        let formats = json.pointer("/streamingData/adaptiveFormats").and_then(Value::as_array);
        let itags: Vec<_> = formats.into_iter().flatten().filter_map(|format| Some(format["itag"].as_u64()?.to_string())).collect();
        let history = json.pointer("/playbackTracking/videostatsPlaybackUrl/baseUrl").is_some();
        let status = json.pointer("/playabilityStatus/status").and_then(Value::as_str).unwrap_or("no status");
        Ok(format!("{status}, formats {}, address for the history {}", itags.join(" "), if history { "there" } else { "missing" }))
    }
    /// Puts a song into the account's history, as the site does while playing. `false`: it can't be there. An error may pass.
    pub async fn played(&self, video_id: &str) -> Result<bool, String> {
        const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let answer = self.0.post("player", player_request(video_id)).await.map_err(|error| error.to_string())?;
        let url = answer.json.pointer("/playbackTracking/videostatsPlaybackUrl/baseUrl").and_then(Value::as_str);
        let Some(mut url) = url.and_then(|url| Url::parse(url).ok()) else {
            let status = answer.json.pointer("/playabilityStatus/status").and_then(Value::as_str).unwrap_or("no status");
            tracing::warn!("YouTube Music gave no address for the history: {}, {status}", answer.status.as_u16());
            return if answer.status.is_success() { Ok(false) } else { Err(format!("YouTube Music answered {}", answer.status.as_u16())) };
        };
        // The cookies go along
        let host = url.host_str().unwrap_or_default();
        let ours: Url = self.0.origin().parse().map_err(|_| "The origin isn’t an address")?;
        if ours.host_str() != Some(host) && !host.ends_with(".youtube.com") {
            tracing::warn!("YouTube Music gave a strange address for the history");
            return Ok(false);
        }
        let nonce: String = (0..16).map(|_| char::from(LETTERS[rand::random_range(0..LETTERS.len())])).collect();
        url.query_pairs_mut().append_pair("ver", "2").append_pair("c", "WEB_REMIX").append_pair("cpn", &nonce);
        let answer = self.0.send(url, |http, url| http.get(url)).await.map_err(|error| error.to_string())?;
        if answer.status().is_success() { Ok(true) } else { Err(format!("YouTube Music answered {}", answer.status().as_u16())) }
    }
    /// Whether the account's history has this song. `None` if it can't be read.
    pub async fn remembers(&self, video_id: &str) -> Option<bool> {
        let request = Map::from_iter([("browseId".to_owned(), "FEmusic_history".into())]);
        let answer = self.0.post("browse", request).await.ok().filter(|answer| answer.status.is_success())?;
        Some(answer.json.to_string().contains(&format!("\"{video_id}\"")))
    }
    /// Ends the login at Google too, and says whether it did.
    pub async fn sign_out(&self) -> Result<(), String> {
        const FAILED: &str = "Google could not be told.";
        if self.has_ended() {
            return Ok(());
        }
        let account = self.0.account().ok_or(FAILED)?;
        let before = account.now();
        let url = format!("{}/logout", self.0.origin()).parse().map_err(|_| FAILED)?;
        self.0.send(url, |http, url| http.get(url)).await.map_err(|error| {
            tracing::warn!("Signing out: {error}");
            FAILED
        })?;
        account.set_ended(true);
        // The answer only empties a browser. Whether the login still works, only trying it tells
        let still = Api::new(http(), self.0.origin().to_owned(), Some(Account::new(before, Arc::new(|_| {}), account::RENEWAL)));
        match still.session().await {
            Err(ApiError::SignedOut) => Ok(()),
            _ => Err("The sign-in is gone from this computer, but Google still accepts it. To end it, open your Google Account → Security → Your devices.".into()),
        }
    }

    /// Forwards a reading request as the web client. Others are refused without asking YouTube.
    /// Lyrics are the exception: they come with times if there are any, which only the phone apps get.
    pub async fn forward(&self, endpoint: &str, body: Map<String, Value>) -> Reply {
        let account = self.0.account().is_some();
        if !READS.contains(&endpoint) && !(account && WRITES.contains(&endpoint)) {
            let message = "YouTube Music needs you to sign in for that.";
            return Reply::failure(401, message, "UNAUTHENTICATED");
        }
        let lyrics = body.get("browseId").and_then(Value::as_str).filter(|id| endpoint == "browse" && id.starts_with(LYRICS));
        if let Some(id) = lyrics
            && let Some(json) = self.timed_lyrics(id).await
        {
            return Reply { status: 200, json };
        }
        let actions = body.get("actions").and_then(Value::as_array);
        let adds = actions.is_some_and(|actions| actions.iter().any(|action| action["action"] == "ACTION_ADD_VIDEO"));
        match self.0.post(endpoint, body).await {
            // Which it says of a song that is in a playlist already, among others
            Ok(answer) if answer.json["status"] == "STATUS_FAILED" => {
                let message = if adds {
                    "YouTube Music didn’t save that. It may be in the playlist already."
                } else {
                    "YouTube Music didn’t do that."
                };
                Reply::failure(409, message, "FAILED_PRECONDITION")
            }
            Ok(mut answer) => {
                entities::fill_in(&mut answer.json);
                Reply { status: answer.status.as_u16(), json: answer.json }
            }
            Err(ApiError::SignedOut) => Reply::failure(401, SIGNED_OUT, "UNAUTHENTICATED"),
            Err(error @ ApiError::NotJson(_)) => Reply::failure(502, &error.to_string(), "UNAVAILABLE"),
            Err(error) => {
                tracing::error!("{endpoint} failed: {error}");
                Reply::failure(502, "YouTube Music could not be reached.", "UNAVAILABLE")
            }
        }
    }

    /// `None` when the web client's answer is as good, or the phone app's failed.
    async fn timed_lyrics(&self, id: &str) -> Option<Value> {
        let request = Map::from_iter([("browseId".to_owned(), id.into())]);
        let answer = self.0.post_as_phone("browse", request).await;
        let mut answer = answer.inspect_err(|error| tracing::warn!("Timed lyrics: {error}")).ok()?;
        let data = answer.pointer_mut("/contents/elementRenderer/newElement/type/componentType/model/timedLyricsModel/lyricsData")?;
        let lines = data.get_mut("timedLyricsData")?.take();
        if !LyricsData::deserialize(json!({ "timedLyricsData": lines })).ok()?.is_timed() {
            return None;
        }
        // The rest is half a megabyte of switches for experiments
        let data = json!({ "timedLyricsData": lines, "sourceMessage": data.get("sourceMessage") });
        let model = json!({ "timedLyricsModel": { "lyricsData": data } });
        Some(json!({ "contents": { "elementRenderer": { "newElement": { "type": { "componentType": { "model": model } } } } } }))
    }
}

/// Without the time, which is that of the site's player in days, every song is said to be unplayable, and the history left out.
fn player_request(video_id: &str) -> Map<String, Value> {
    let days = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs() / (24 * 60 * 60);
    let playback = json!({ "contentPlaybackContext": { "signatureTimestamp": days.saturating_sub(1) } });
    Map::from_iter([("videoId".to_owned(), video_id.into()), ("playbackContext".to_owned(), playback)])
}

/// The names of what is in an answer, without anything that is about the listener.
fn shape(answer: &Value) -> String {
    fn collect<'a>(node: &'a Value, names: &mut std::collections::BTreeSet<&'a str>) {
        match node {
            Value::Array(items) => items.iter().for_each(|item| collect(item, names)),
            Value::Object(fields) => fields.iter().for_each(|(name, value)| {
                if ["Renderer", "Action", "Endpoint", "Item"].iter().any(|end| name.ends_with(end)) {
                    names.insert(name);
                }
                collect(value, names);
            }),
            _ => {}
        }
    }
    let mut names = Default::default();
    collect(answer, &mut names);
    names.into_iter().collect::<Vec<_>>().join(", ")
}

fn http() -> Client {
    // It has no cookie store unless given one
    Client::builder().user_agent(USER_AGENT).timeout(TIMEOUT).build().expect("TLS is available")
}
