//! Between GPUI's executor and tokio's: calls to the background process, and pictures from there or the web.
use std::{sync::Arc, time::Duration};

use anyhow::{Result, anyhow, bail};
use avocado_daemon::client::Client;
use futures::{FutureExt, StreamExt, future::BoxFuture};
use gpui_kit::http_client::{AsyncBody, HttpClient, Request, Response, Url, http::HeaderValue};
use moka::future::Cache;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::runtime::Handle;

const CACHE_BYTES: u64 = 96 << 20;
const LARGEST_PICTURE: usize = 16 << 20;

#[derive(Clone)]
pub struct Api {
    client: Client,
    runtime: Handle,
    web: reqwest::Client,
    pictures: Cache<String, Arc<[u8]>>,
}
impl Api {
    pub fn new(client: Client, runtime: Handle) -> Result<Self> {
        let pictures = Cache::builder().weigher(|_, bytes: &Arc<[u8]>| bytes.len() as u32).max_capacity(CACHE_BYTES).build();
        Ok(Self { client, runtime, web: reqwest::Client::builder().timeout(Duration::from_secs(20)).build()?, pictures })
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
        let task = self.runtime.spawn(async move {
            let json = client.post(endpoint, body).await?;
            serde_json::from_value(json).map_err(|error| {
                tracing::warn!("{endpoint}: {error}");
                anyhow!("The answer could not be read.")
            })
        });
        async move { task.await? }.boxed()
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
