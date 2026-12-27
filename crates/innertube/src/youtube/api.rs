//! Requests to InnerTube as the web client of YouTube Music.
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::{Client, RequestBuilder, StatusCode, Url, header};
use serde_json::{Map, Value, json};
use tokio::sync::Mutex;

use super::{
    account::Account,
    session::{CLIENT_ID, CLIENT_NAME, CLIENT_VERSION, Identity, Session},
};

/// YouTube Music for iOS, by its number.
const PHONE: (&str, &str) = ("26", "7.01.05");
const MAX_AGE: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// Without its address, since these are logged.
    #[error(transparent)]
    Http(reqwest::Error),
    #[error("The site answered {0}")]
    NoSession(StatusCode),
    #[error("The site has changed shape")]
    SessionShape,
    #[error("YouTube Music answered {0} without JSON.")]
    NotJson(u16),
    #[error("YouTube Music answered {0}")]
    Status(u16),
    #[error("The sign-in is over")]
    SignedOut,
}
impl From<reqwest::Error> for ApiError {
    fn from(error: reqwest::Error) -> Self {
        Self::Http(error.without_url())
    }
}

pub struct Answer {
    pub status: StatusCode,
    pub json: Value,
}

pub struct Api {
    http: Client,
    origin: String,
    account: Option<Account>,
    /// Locked while it is fetched, so that requests at the same time share one.
    session: Mutex<Option<(Arc<Session>, Instant)>>,
}

impl Api {
    pub fn new(http: Client, origin: String, account: Option<Account>) -> Self {
        Self { http, origin, account, session: Mutex::default() }
    }
    pub fn http(&self) -> &Client {
        &self.http
    }
    pub fn origin(&self) -> &str {
        &self.origin
    }
    pub fn account(&self) -> Option<&Account> {
        self.account.as_ref()
    }

    /// Asks as the browser that the listener signed in with, and takes over new cookies.
    pub async fn send(&self, url: Url, request: impl FnOnce(&Client, Url) -> RequestBuilder) -> Result<reqwest::Response, ApiError> {
        let mut request = request(&self.http, url.clone());
        if let Some(account) = &self.account {
            request = request.header(header::USER_AGENT, account.agent()).header(header::COOKIE, account.cookies_for(&url));
        }
        let response = request.send().await?;
        if let Some(account) = &self.account
            // After being sent elsewhere, they are of somebody else
            && response.url().host_str() == url.host_str()
        {
            account.take(response.headers(), &url);
        }
        Ok(response)
    }
    fn url(&self, path: &str) -> Url {
        format!("{}{path}", self.origin).parse().expect("the origin is an address")
    }

    pub async fn post(&self, endpoint: &str, request: Map<String, Value>) -> Result<Answer, ApiError> {
        let Some(account) = &self.account else { return self.ask(endpoint, request).await };
        account.renew(&self.http, "they are old", false).await;
        match self.ask(endpoint, request.clone()).await {
            Ok(answer) if answer.status == StatusCode::UNAUTHORIZED => {}
            Err(ApiError::SignedOut) => {}
            answer => {
                if answer.is_ok() {
                    account.set_ended(false);
                }
                return answer;
            }
        }
        // Renewed cookies may be all that is missing
        account.renew(&self.http, "a refusal", true).await;
        *self.session.lock().await = None;
        match self.ask(endpoint, request).await {
            Ok(answer) if answer.status == StatusCode::UNAUTHORIZED => {
                account.set_ended(true);
                Err(ApiError::SignedOut)
            }
            Err(ApiError::SignedOut) => {
                account.set_ended(true);
                Err(ApiError::SignedOut)
            }
            answer => answer,
        }
    }

    async fn ask(&self, endpoint: &str, mut request: Map<String, Value>) -> Result<Answer, ApiError> {
        let session = self.session().await?;
        let Session { visitor_data, identity } = &*session;
        let channel = self.account.as_ref().and_then(Account::channel);
        let mut user = json!({ "lockedSafetyMode": false });
        if let Some(channel) = &channel {
            user["onBehalfOfUser"] = channel.as_str().into();
        }
        request.insert(
            "context".into(),
            json!({
                "client": {
                    "clientName": CLIENT_NAME, "clientVersion": CLIENT_VERSION, "visitorData": visitor_data,
                    "hl": "en", "platform": "DESKTOP",
                },
                "user": user,
                "request": { "useSsl": true },
            }),
        );
        let origin = &self.origin;
        let proof = self.account.as_ref().zip(identity.as_ref());
        let response = self.send(self.url(&format!("/youtubei/v1/{endpoint}?prettyPrint=false")), |http, url| {
            let request = http
                .post(url)
                .header(header::ORIGIN, origin)
                .header(header::REFERER, format!("{origin}/"))
                .header("x-youtube-client-name", CLIENT_ID)
                .header("x-youtube-client-version", CLIENT_VERSION)
                .header("x-goog-visitor-id", visitor_data)
                .json(&request);
            match proof {
                Some((account, identity)) => prove(request, account, identity, origin, channel.as_deref()),
                None => request,
            }
        });
        let response = response.await?;
        let status = response.status();
        // A rejected session may be the cause, so the next request starts a new one
        if matches!(status, StatusCode::BAD_REQUEST | StatusCode::FORBIDDEN) {
            self.drop_session(&session).await;
        }
        let body = response.bytes().await?;
        match serde_json::from_slice(&body) {
            Ok(json @ (Value::Object(_) | Value::Array(_))) => Ok(Answer { status, json }),
            _ => Err(ApiError::NotJson(status.as_u16())),
        }
    }

    /// As the phone app, which gets some things that the site doesn't. It needs no session.
    pub async fn post_as_phone(&self, endpoint: &str, mut request: Map<String, Value>) -> Result<Value, ApiError> {
        let (name, version) = PHONE;
        request.insert("context".into(), json!({ "client": { "clientName": name, "clientVersion": version, "hl": "en" } }));
        let url = format!("{}/youtubei/v1/{endpoint}?prettyPrint=false", self.origin);
        let response = self.http.post(url).json(&request).send().await?;
        let status = response.status();
        if !status.is_success() {
            return Err(ApiError::Status(status.as_u16()));
        }
        response.json().await.map_err(|_| ApiError::NotJson(status.as_u16()))
    }

    pub async fn session(&self) -> Result<Arc<Session>, ApiError> {
        let mut current = self.session.lock().await;
        if let Some((session, since)) = &*current
            && since.elapsed() < MAX_AGE
        {
            return Ok(session.clone());
        }
        // Only the page itself says who is signed in
        let path = if self.account.is_some() { "/" } else { "/sw.js_data" };
        let response = self.send(self.url(path), |http, url| http.get(url)).await?;
        if !response.status().is_success() {
            return Err(ApiError::NoSession(response.status()));
        }
        let source = response.text().await?;
        let session = if self.account.is_some() { Session::of_page(&source) } else { Session::parse(&source) };
        let session = session.ok_or(ApiError::SessionShape)?;
        if self.account.is_some() && session.identity.is_none() {
            return Err(ApiError::SignedOut);
        }
        tracing::info!("{CLIENT_NAME} ({CLIENT_ID}) {CLIENT_VERSION}");
        let session = Arc::new(session);
        *current = Some((session.clone(), Instant::now()));
        Ok(session)
    }

    async fn drop_session(&self, rejected: &Arc<Session>) {
        let mut current = self.session.lock().await;
        // Another request may have replaced it already
        if matches!(&*current, Some((session, _)) if Arc::ptr_eq(session, rejected)) {
            *current = None;
        }
    }
}

fn prove(request: RequestBuilder, account: &Account, identity: &Identity, origin: &str, channel: Option<&str>) -> RequestBuilder {
    let mut request =
        request.header("x-origin", origin).header("x-goog-authuser", &identity.index).header("x-youtube-bootstrap-logged-in", "true");
    if let Some(proof) = account.authorization(origin, identity) {
        request = request.header(header::AUTHORIZATION, proof);
    }
    match channel {
        Some(channel) => request.header("x-goog-pageid", channel),
        None => request,
    }
}
