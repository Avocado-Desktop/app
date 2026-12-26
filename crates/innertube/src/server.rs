//! What pages and songs come from.
use std::{io, pin::Pin, sync::Arc};

use bytes::Bytes;
use serde_json::{Map, Value, json};

pub type Body = Map<String, Value>;
pub type Answer<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub json: Value,
}
impl Reply {
    pub fn ok(json: Value) -> Self {
        Self { status: 200, json }
    }
    /// `message` is shown to people, `status` is for programs.
    pub fn failure(code: u16, message: &str, status: &str) -> Self {
        Self { status: code, json: json!({ "error": { "code": code, "message": message, "status": status } }) }
    }
    pub fn not_found() -> Self {
        Self::failure(404, "Requested entity was not found.", "NOT_FOUND")
    }
    pub fn is_ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
    /// It could not be asked, as opposed to: it had no answer.
    pub fn is_unreachable(&self) -> bool {
        self.status == 502
    }
}

/// Answers in the format of YouTube Music.
pub trait Server: Send + Sync {
    /// Tells it apart from others, for what is remembered of it.
    fn id(&self) -> &str;
    /// What its addresses start with.
    fn origin(&self) -> &str;
    fn post<'a>(&'a self, endpoint: &'a str, body: Body) -> Answer<'a, Reply>;
    /// The sound behind a `player` response.
    fn file<'a>(&'a self, video_id: &'a str) -> Answer<'a, Option<Arc<dyn File>>>;
    /// Has a song at hand that is about to be needed.
    fn prepare<'a>(&'a self, _video_id: &'a str) -> Answer<'a, ()> {
        Box::pin(async {})
    }
}

#[expect(clippy::len_without_is_empty, reason = "a song is never empty")]
pub trait File: Send + Sync {
    fn len(&self) -> u64;
    fn mime_type(&self) -> &str;
    /// Up to `count` bytes, and none only at the end. Blocks while they are made or downloaded.
    fn read(&self, at: u64, count: usize) -> io::Result<Bytes>;
}
