//! The local HTTP server. Everything needs the token: any web page can send requests to a local port.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::SeqCst},
};

use avocado_innertube::youtube::Reply;
use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        Path, Query, Request, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{
        HeaderMap, StatusCode,
        header::{ACCEPT_RANGES, AUTHORIZATION, CACHE_CONTROL, CONTENT_RANGE, CONTENT_TYPE, RANGE},
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::broadcast::error::RecvError;

use crate::{
    backend::{Backend, File, failure},
    player::Handle,
    protocol::{Command, Event, Health, Source},
};

/// The most that is sent for one range request. Players ask for the rest.
const MAX_RANGE: usize = 1 << 20;

pub struct Server {
    pub backend: Arc<Backend>,
    pub player: Handle,
    pub token: String,
    pub build: String,
    pub forced_source: Option<Source>,
    /// How many windows are connected.
    pub windows: AtomicUsize,
}
type Shared = State<Arc<Server>>;

pub fn router(server: Arc<Server>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/command", post(command))
        .route("/events", get(events))
        .route("/youtubei/v1/{*endpoint}", post(innertube))
        .route("/videoplayback", get(videoplayback))
        .route("/img/{file}", get(cover))
        .layer(middleware::from_fn_with_state(server.clone(), authorize))
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(server)
}

async fn authorize(State(server): Shared, request: Request, next: Next) -> Response {
    let given = request.headers().get(AUTHORIZATION).and_then(|value| value.to_str().ok()).and_then(|value| value.strip_prefix("Bearer "));
    if given == Some(&server.token) { next.run(request).await } else { StatusCode::UNAUTHORIZED.into_response() }
}

async fn health(State(server): Shared) -> Json<Health> {
    Json(Health { build: server.build.clone(), forced_source: server.forced_source, windows: server.windows.load(SeqCst) })
}
async fn command(State(server): Shared, Json(command): Json<Command>) -> StatusCode {
    server.player.send(command);
    StatusCode::NO_CONTENT
}

async fn innertube(State(server): Shared, Path(endpoint): Path<String>, body: Bytes) -> Response {
    let Reply { status, json } = match serde_json::from_slice(&body) {
        Ok(Value::Object(body)) => server.backend.post(&endpoint, body).await,
        _ => failure(400, "Request body must be a JSON object.", "INVALID_ARGUMENT"),
    };
    (StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY), Json(json)).into_response()
}

async fn cover(Path(file): Path<String>) -> Response {
    let Some(id) = file.strip_suffix(".svg") else { return StatusCode::NOT_FOUND.into_response() };
    let headers = [(CONTENT_TYPE, "image/svg+xml"), (CACHE_CONTROL, "public, max-age=86400")];
    (headers, avocado_catalog::cover_svg(id)).into_response()
}

#[derive(Deserialize)]
struct Wanted {
    #[serde(default)]
    id: String,
}
async fn videoplayback(State(server): Shared, Query(wanted): Query<Wanted>, headers: HeaderMap) -> Response {
    let Some(file) = server.backend.file(&wanted.id).await else { return StatusCode::NOT_FOUND.into_response() };
    let (len, kind) = match &file {
        File::Synthesized(song) => (song.len() as usize, "audio/wav"),
        File::Fetched(bytes, kind) => (bytes.len(), kind.as_str()),
    };
    let range = headers.get(RANGE).and_then(|range| range.to_str().ok());
    let Some((start, end)) = part_of(range, len) else {
        return (StatusCode::RANGE_NOT_SATISFIABLE, [(CONTENT_RANGE, format!("bytes */{len}"))]).into_response();
    };
    let common = [(CONTENT_TYPE, kind.to_owned()), (ACCEPT_RANGES, "bytes".to_owned())];
    let bytes = match file {
        File::Synthesized(song) => {
            // Composes what is asked for, on the spot
            let compose = move || {
                let mut bytes = Vec::with_capacity(end - start);
                while bytes.len() < end - start {
                    let part = song.read((start + bytes.len()) as u64, end - start - bytes.len());
                    if part.is_empty() {
                        break;
                    }
                    bytes.extend(part);
                }
                bytes
            };
            tokio::task::spawn_blocking(compose).await.unwrap_or_default().into()
        }
        File::Fetched(bytes, _) => bytes.slice(start..end),
    };
    if range.is_none() {
        return (common, bytes).into_response();
    }
    (StatusCode::PARTIAL_CONTENT, common, [(CONTENT_RANGE, format!("bytes {start}-{}/{len}", end - 1))], bytes).into_response()
}
/// Start and end of what to send. None: the range is outside the file.
fn part_of(range: Option<&str>, len: usize) -> Option<(usize, usize)> {
    let Some((from, to)) = range.and_then(|range| range.strip_prefix("bytes=")?.split_once('-')) else { return Some((0, len)) };
    let (start, last) = match (from.trim().parse::<usize>(), to.trim().parse::<usize>()) {
        (Ok(from), Ok(to)) => (from, to),
        (Ok(from), Err(_)) => (from, usize::MAX),
        // The last so many bytes
        (Err(_), Ok(count)) if count > 0 => (len.saturating_sub(count), usize::MAX),
        _ => return None,
    };
    let end = last.saturating_add(1).min(len).min(start.saturating_add(MAX_RANGE));
    (start < end).then_some((start, end))
}

async fn events(State(server): Shared, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(async move |socket| {
        server.windows.fetch_add(1, SeqCst);
        talk(&server, socket).await;
        server.windows.fetch_sub(1, SeqCst);
        // The process may have nothing left to run for
        server.player.window_closed();
    })
}
async fn talk(server: &Server, mut socket: WebSocket) {
    // Before the snapshot, so that nothing falls in between
    let mut events = server.player.subscribe();
    if snapshot(server, &mut socket).await.is_err() {
        return;
    }
    loop {
        tokio::select! {
            event = events.recv() => {
                let sent = match event {
                    Ok(event) => send(&mut socket, &event).await,
                    Err(RecvError::Lagged(_)) => snapshot(server, &mut socket).await,
                    Err(RecvError::Closed) => return,
                };
                if sent.is_err() { return }
            }
            message = socket.recv() => match message {
                Some(Ok(Message::Text(json))) => match serde_json::from_str(&json) {
                    Ok(command) => server.player.send(command),
                    Err(error) => tracing::warn!("Not a command: {error}"),
                },
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => {}
            }
        }
    }
}
async fn snapshot(server: &Server, socket: &mut WebSocket) -> Result<(), axum::Error> {
    let now = server.player.now().borrow().clone();
    let source = Event::Source { source: server.backend.source(), locked: server.forced_source.is_some() };
    for event in [source, Event::Queue(now.queue), Event::Tabs(now.tabs), Event::Status(now.status)] {
        send(socket, &event).await?;
    }
    Ok(())
}
async fn send(socket: &mut WebSocket, event: &Event) -> Result<(), axum::Error> {
    let json = serde_json::to_string(event).map_err(axum::Error::new)?;
    socket.send(Message::text(json)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(part_of(None, 10), Some((0, 10)));
        assert_eq!(part_of(Some("bytes=2-4"), 10), Some((2, 5)));
        assert_eq!(part_of(Some("bytes=8-"), 10), Some((8, 10)));
        assert_eq!(part_of(Some("bytes=-3"), 10), Some((7, 10)));
        assert_eq!(part_of(Some("bytes=0-"), MAX_RANGE * 3), Some((0, MAX_RANGE)));
        assert_eq!(part_of(Some("bytes=10-"), 10), None);
        assert_eq!(part_of(Some("bytes=5-2"), 10), None);
        assert_eq!(part_of(Some("bytes=-0"), 10), None);
    }
}
