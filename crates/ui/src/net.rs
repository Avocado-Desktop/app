//! Between GPUI's executor and tokio's: calls to the background process, and pictures from there or the web.
use std::{sync::Arc, time::Duration};

use anyhow::{Result, anyhow, bail};
use avocado_daemon::{
    client::Client,
    protocol::{Part, ProfileRequest, Storage},
};
use avocado_innertube::PageResponse;
use futures::{FutureExt, StreamExt, future::BoxFuture};
use gpui_kit::http_client::{AsyncBody, HttpClient, Request, Response, Url, http::HeaderValue};
use moka::future::Cache;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::{
    runtime::Handle,
    sync::watch,
    time::{sleep, timeout},
};

use crate::state::{Position, Restored, Visit};

const CACHE_BYTES: u64 = 96 << 20;
const SETTLE: Duration = Duration::from_millis(200);
/// For the background process, while nothing can be seen.
const PATIENCE: Duration = Duration::from_secs(1);
const LARGEST_PICTURE: usize = 16 << 20;

#[derive(Clone)]
pub struct Api {
    client: Client,
    runtime: Handle,
    web: reqwest::Client,
    pictures: Cache<String, Arc<[u8]>>,
    position: Arc<watch::Sender<Option<Position>>>,
}
impl Api {
    pub fn new(client: Client, runtime: Handle) -> Result<Self> {
        let pictures = Cache::builder().weigher(|_, bytes: &Arc<[u8]>| bytes.len() as u32).max_capacity(CACHE_BYTES).build();
        let (position, mut positions) = watch::channel(None::<Position>);
        let keeping = client.clone();
        runtime.spawn(async move {
            while positions.changed().await.is_ok() {
                // Scrolling changes it all the time
                sleep(SETTLE).await;
                let position = positions.borrow_and_update().clone();
                keep(&keeping, position).await;
            }
        });
        Ok(Self {
            position: Arc::new(position),
            client,
            runtime,
            web: reqwest::Client::builder().timeout(Duration::from_secs(20)).build()?,
            pictures,
        })
    }
    pub fn client(&self) -> &Client {
        &self.client
    }
    pub fn runtime(&self) -> &Handle {
        &self.runtime
    }

    /// Runs to the end even if the answer is no longer wanted. Errors are fit to be shown.
    pub fn post<T: DeserializeOwned + Send + 'static>(&self, endpoint: &'static str, body: Value) -> BoxFuture<'static, Result<T>> {
        let client = self.client.clone();
        self.read(endpoint, async move { client.post(endpoint, body).await })
    }
    fn read<T: DeserializeOwned + Send + 'static>(
        &self,
        endpoint: &'static str,
        answer: impl Future<Output = Result<Value>> + Send + 'static,
    ) -> BoxFuture<'static, Result<T>> {
        let task = self.runtime.spawn(async move {
            let json = answer.await?;
            serde_json::from_value(json).map_err(|error| {
                tracing::warn!("{endpoint}: {error}");
                anyhow!("The answer could not be read.")
            })
        });
        async move { task.await? }.boxed()
    }

    /// The same for a page, or the next part of one, that the next window can show again.
    pub fn post_page(&self, endpoint: &'static str, body: Value, visit: Visit) -> BoxFuture<'static, Result<PageResponse>> {
        let client = self.client.clone();
        self.read(endpoint, async move { client.post_page(endpoint, body, visit).await })
    }
    /// A page as the last window showed it, if it is still there.
    pub fn kept_page(&self, visit: Visit) -> BoxFuture<'static, Option<Vec<Part<PageResponse>>>> {
        let client = self.client.clone();
        let task = self.runtime.spawn(async move {
            let kept = client.kept_page(visit).await;
            kept.unwrap_or_else(|error| {
                tracing::warn!("A page of the last window: {error:#}");
                None
            })
        });
        async move { task.await.ok().flatten().filter(|parts| !parts.is_empty()) }.boxed()
    }

    /// Waits for the answer, so that nothing else is shown before.
    pub fn welcome(&self) -> Restored {
        self.runtime.block_on(async {
            let welcome = match timeout(PATIENCE, self.client.welcome()).await {
                Ok(Ok(welcome)) => welcome,
                Ok(Err(error)) => {
                    tracing::warn!("What a new window needs: {error:#}");
                    Default::default()
                }
                Err(_) => Default::default(),
            };
            let position = welcome.view.and_then(Position::of_view);
            let page = match &position {
                Some(position) => timeout(PATIENCE, self.kept_page(position.router.visit())).await.ok().flatten(),
                None => None,
            };
            Restored { position, page, start: welcome.start, profiles: welcome.profiles }
        })
    }
    /// Errors are fit to be shown.
    pub fn profiles(&self, request: ProfileRequest) -> BoxFuture<'static, Result<Value>> {
        let client = self.client.clone();
        let task = self.runtime.spawn(async move { client.profiles(&request).await });
        async move { task.await? }.boxed()
    }
    /// Errors are fit to be shown.
    pub fn storage(&self) -> BoxFuture<'static, Result<Storage>> {
        let client = self.client.clone();
        let task = self.runtime.spawn(async move { client.storage().await });
        async move { task.await? }.boxed()
    }
    /// Removes the kept songs and videos, except for the current one, and says what is there then.
    pub fn clear_cache(&self) -> BoxFuture<'static, Result<Storage>> {
        let client = self.client.clone();
        let task = self.runtime.spawn(async move {
            client.clear_cache().await?;
            client.storage().await
        });
        async move { task.await? }.boxed()
    }
    /// Tells the background process where the window is, soon.
    pub fn remember(&self, position: Position) {
        self.position.send_if_modified(|last| {
            let changed = last.as_ref() != Some(&position);
            *last = Some(position);
            changed
        });
    }
    #[cfg(test)]
    pub fn position(&self) -> Option<Position> {
        self.position.borrow().clone()
    }
    /// Now, since the window is gone.
    pub fn remember_at_last(&self) {
        let position = self.position.borrow().clone();
        // The background process may be gone too
        let _ = self.runtime.block_on(async { timeout(PATIENCE, keep(&self.client, position)).await });
    }

    pub fn picture(&self, url: String) -> BoxFuture<'static, Result<Arc<[u8]>>> {
        let (this, url) = (self.clone(), self.client.absolute(&url));
        let task = self.runtime.spawn(async move {
            let load = this.load_picture(&url);
            this.pictures.try_get_with(url.clone(), load).await.map_err(|error| anyhow!("{url}: {error:#}"))
        });
        async move { task.await? }.boxed()
    }
    async fn load_picture(&self, url: &str) -> Result<Arc<[u8]>> {
        if self.client.owns(url) {
            return match self.client.file(url).await? {
                (200, bytes) => Ok(bytes.into()),
                (status, _) => bail!("status {status}"),
            };
        }
        if !url.starts_with("https://") {
            bail!("not a web address");
        }
        let response = self.web.get(url).send().await?.error_for_status()?;
        let (mut body, mut bytes) = (response.bytes_stream(), vec![]);
        while let Some(chunk) = body.next().await {
            bytes.extend_from_slice(&chunk?);
            if bytes.len() > LARGEST_PICTURE {
                bail!("too large");
            }
        }
        Ok(bytes.into())
    }
}

async fn keep(client: &Client, position: Option<Position>) {
    if let Some(position) = position
        && let Err(error) = client.keep_view(&position.to_view()).await
    {
        tracing::debug!("The place in the window was not kept: {error:#}");
    }
}

/// How `img` elements load their pictures.
impl HttpClient for Api {
    fn user_agent(&self) -> Option<&HeaderValue> {
        None
    }
    fn proxy(&self) -> Option<&Url> {
        None
    }
    fn send(&self, request: Request<AsyncBody>) -> BoxFuture<'static, Result<Response<AsyncBody>>> {
        let picture = self.picture(request.uri().to_string());
        async move { Ok(Response::builder().status(200).body(AsyncBody::from(picture.await?.to_vec()))?) }.boxed()
    }
}
