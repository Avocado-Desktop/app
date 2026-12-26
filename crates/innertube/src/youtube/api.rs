//! Requests to InnerTube as the signed-out web client of YouTube Music.
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::{Client, StatusCode, header};
use serde_json::{Map, Value, json};
use tokio::sync::Mutex;

use super::session::{CLIENT_ID, CLIENT_NAME, Session};

/// YouTube Music for iOS, by its number.
const PHONE: (&str, &str) = ("26", "7.01.05");
const MAX_AGE: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// Without its address, since these are logged.
    #[error(transparent)]
    Http(reqwest::Error),
    #[error("sw.js_data answered {0}")]
    NoSession(StatusCode),
    #[error("sw.js_data has changed shape")]
    SessionShape,
    #[error("YouTube Music answered {0} without JSON.")]
    NotJson(u16),
    #[error("YouTube Music answered {0}")]
    Status(u16),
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
    /// Locked while it is fetched, so that requests at the same time share one.
    session: Mutex<Option<(Arc<Session>, Instant)>>,
}

impl Api {
    pub fn new(http: Client, origin: String) -> Self {
        Self { http, origin, session: Mutex::default() }
    }

    pub async fn post(&self, endpoint: &str, mut request: Map<String, Value>) -> Result<Answer, ApiError> {
        let session = self.session().await?;
        let Session { version, visitor_data } = &*session;
        request.insert(
            "context".into(),
            json!({
                "client": {
                    "clientName": CLIENT_NAME, "clientVersion": version, "visitorData": visitor_data,
                    "hl": "en", "platform": "DESKTOP",
                },
                "user": { "lockedSafetyMode": false },
                "request": { "useSsl": true },
            }),
        );
        let origin = &self.origin;
        let response = self
            .http
            .post(format!("{origin}/youtubei/v1/{endpoint}?prettyPrint=false"))
            .header(header::ORIGIN, origin)
            .header(header::REFERER, format!("{origin}/"))
            .header("x-youtube-client-name", CLIENT_ID)
            .header("x-youtube-client-version", version)
            .header("x-goog-visitor-id", visitor_data)
            .json(&request)
            .send()
            .await?;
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

    async fn session(&self) -> Result<Arc<Session>, ApiError> {
        let mut current = self.session.lock().await;
        if let Some((session, since)) = &*current
            && since.elapsed() < MAX_AGE
        {
            return Ok(session.clone());
        }
        let url = format!("{}/sw.js_data", self.origin);
        let response = self.http.get(url).send().await?;
        if !response.status().is_success() {
            return Err(ApiError::NoSession(response.status()));
        }
        let session = Session::parse(&response.text().await?).ok_or(ApiError::SessionShape)?;
        tracing::info!("{CLIENT_NAME} ({CLIENT_ID}) {}", session.version);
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
