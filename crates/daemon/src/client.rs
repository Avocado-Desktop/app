//! The window's side of the connection.
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use futures::{SinkExt, StreamExt};
use reqwest::{
    StatusCode,
    header::{AUTHORIZATION, CONTENT_RANGE, HeaderMap, HeaderValue, RANGE},
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
use url::Url;

use crate::{
    instance::Address,
    protocol::{Command, Event, Health, Part, ProfileRequest, Storage, View, Welcome},
};

const TIMEOUT: Duration = Duration::from_secs(40);
/// A server is tried in several ways, and the listener may have to unlock the system's keyring.
const SLOW: Duration = Duration::from_secs(180);
const LONGEST: Duration = Duration::from_secs(60 * 60);

/// Cheap to clone. Its methods need a tokio runtime.
#[derive(Debug, Clone)]
pub struct Client {
    http: reqwest::Client,
    base: Url,
    authorization: HeaderValue,
}
impl Client {
    pub fn new(address: &Address) -> Result<Self> {
        let mut authorization = HeaderValue::from_str(&format!("Bearer {}", address.token))?;
        authorization.set_sensitive(true);
        let headers = HeaderMap::from_iter([(AUTHORIZATION, authorization.clone())]);
        // Never through a proxy, and never on to somewhere else: the token goes with every request
        let http = reqwest::Client::builder().default_headers(headers).no_proxy().redirect(reqwest::redirect::Policy::none());
        Ok(Self { http: http.timeout(TIMEOUT).build()?, base: address.url.parse()?, authorization })
    }
    /// Whether this address is the background process's own, such as a generated cover.
    pub fn owns(&self, url: &str) -> bool {
        Url::parse(url).is_ok_and(|url| url.origin() == self.base.origin())
    }
    /// The full address of something in a response. Generated covers come without the part that changes at every start.
    pub fn absolute(&self, url: &str) -> String {
        if url.starts_with('/') { self.base.join(url).map(String::from).unwrap_or_default() } else { url.to_owned() }
    }
    fn url(&self, path: &str) -> Result<Url> {
        let url = self.base.join(path)?;
        if url.origin() != self.base.origin() {
            bail!("not an address of the background process: {path}");
        }
        Ok(url)
    }

    pub async fn health(&self) -> Result<Health> {
        let request = self.http.get(self.url("/health")?).timeout(Duration::from_secs(2));
        Ok(request.send().await?.error_for_status()?.json().await?)
    }
    /// For when there is no [`connect`](Self::connect)ion.
    pub async fn send(&self, command: &Command) -> Result<()> {
        self.http.post(self.url("/command")?).json(command).send().await?.error_for_status()?;
        Ok(())
    }
    /// A call in the InnerTube format. Errors are fit to be shown.
    pub async fn post(&self, endpoint: &str, body: Value) -> Result<Value> {
        self.ask(self.url(&format!("/youtubei/v1/{endpoint}"))?, body).await
    }
    /// The same for a page, or the next part of one, that is kept for the next window. `visit` tells it from others.
    pub async fn post_page(&self, endpoint: &str, body: Value, visit: u64) -> Result<Value> {
        self.ask(self.url(&format!("/youtubei/v1/{endpoint}?visit={visit}"))?, body).await
    }
    async fn ask(&self, url: Url, body: Value) -> Result<Value> {
        let endpoint = url.path().to_owned();
        let context = json!({ "client": { "clientName": "WEB_REMIX", "clientVersion": env!("CARGO_PKG_VERSION"), "hl": "en" } });
        let mut request = json!({ "context": context });
        if let (Some(request), Value::Object(body)) = (request.as_object_mut(), body) {
            request.extend(body.into_iter().filter(|(_, value)| !value.is_null()));
        }
        self.answer(&endpoint, self.http.post(url).json(&request)).await
    }
    async fn answer(&self, what: &str, request: reqwest::RequestBuilder) -> Result<Value> {
        let response = request.send().await.map_err(|error| {
            tracing::warn!("{what}: {error}");
            anyhow!("Avocado’s background process is not responding.")
        })?;
        let ok = response.status().is_success();
        let json: Option<Value> = response.json().await.ok();
        match json {
            Some(json) if ok => Ok(json),
            json => {
                let message = json.as_ref().and_then(|json| json.pointer("/error/message")?.as_str());
                Err(anyhow!("{}", message.unwrap_or("That didn’t work.")))
            }
        }
    }
    /// For a new window.
    pub async fn welcome(&self) -> Result<Welcome> {
        Ok(self.http.get(self.url("/view")?).send().await?.error_for_status()?.json().await?)
    }
    /// Errors are fit to be shown.
    pub async fn profiles(&self, request: &ProfileRequest) -> Result<Value> {
        let slow = match request {
            // As long as the listener takes
            ProfileRequest::OpenGoogle | ProfileRequest::OpenGoogleAgain => LONGEST,
            _ => SLOW,
        };
        self.answer("profiles", self.http.post(self.url("/profiles")?).timeout(slow).json(request)).await
    }
    /// Errors are fit to be shown.
    pub async fn storage(&self) -> Result<Storage> {
        Ok(serde_json::from_value(self.answer("storage", self.http.get(self.url("/storage")?)).await?)?)
    }
    /// Removes the kept songs and videos, except for the current one.
    pub async fn clear_cache(&self) -> Result<()> {
        let response = self.http.delete(self.url("/storage")?).timeout(SLOW).send().await?;
        if response.status().is_success() { Ok(()) } else { Err(anyhow!("The cache couldn’t be cleared.")) }
    }
    pub async fn keep_view(&self, view: &View) -> Result<()> {
        self.http.put(self.url("/view")?).json(view).send().await?.error_for_status()?;
        Ok(())
    }
    /// A page as it was. None: it has to be fetched again.
    pub async fn kept_page<T: DeserializeOwned>(&self, visit: u64) -> Result<Option<Vec<Part<T>>>> {
        let response = self.http.get(self.url(&format!("/view/{visit}"))?).send().await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        Ok(Some(response.error_for_status()?.json().await?))
    }
    /// The part of a song's video that starts at `at`, with as much as is sent at once but no more than `len`. And how long all of it is.
    pub async fn video(&self, video_id: &str, at: u64, len: u64) -> Result<(Vec<u8>, u64)> {
        let mut url = self.url("/video")?;
        url.query_pairs_mut().append_pair("id", video_id);
        let request = self.http.get(url).header(RANGE, format!("bytes={at}-{}", at + len.max(1) - 1));
        let response = request.send().await?.error_for_status()?;
        let total = response.headers().get(CONTENT_RANGE).and_then(|range| range.to_str().ok()?.rsplit_once('/')?.1.parse().ok());
        let total = total.context("nobody knows how long the video is")?;
        Ok((response.bytes().await?.into(), total))
    }
    /// A file, such as a cover, by its path.
    pub async fn file(&self, path: &str) -> Result<(u16, Vec<u8>)> {
        let response = self.http.get(self.url(path)?).send().await?;
        Ok((response.status().as_u16(), response.bytes().await?.into()))
    }

    /// Commands to send, and events until the connection ends. The first events describe the current state.
    pub async fn connect(&self) -> Result<(mpsc::UnboundedSender<Command>, mpsc::UnboundedReceiver<Event>)> {
        let mut url = self.url("/events")?;
        url.set_scheme("ws").map_err(|()| anyhow!("the address has no host"))?;
        let mut request = url.as_str().into_client_request()?;
        request.headers_mut().insert(AUTHORIZATION, self.authorization.clone());
        let (socket, _) = tokio_tungstenite::connect_async(request).await.context("connecting to the background process")?;
        let (mut sink, mut stream) = socket.split();
        let (commands, mut to_send) = mpsc::unbounded_channel::<Command>();
        let (received, events) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    command = to_send.recv() => {
                        let Some(command) = command else { break };
                        let Ok(json) = serde_json::to_string(&command) else { continue };
                        if sink.send(Message::text(json)).await.is_err() { break }
                    }
                    message = stream.next() => match message {
                        Some(Ok(Message::Text(json))) => match serde_json::from_str(&json) {
                            Ok(event) => if received.send(event).is_err() { break },
                            Err(error) => tracing::warn!("Not an event: {error}"),
                        },
                        Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                        Some(Ok(_)) => {}
                    }
                }
            }
            let _ = sink.close().await;
        });
        Ok((commands, events))
    }
}
