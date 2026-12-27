//! The local HTTP server. Everything needs the token: any web page can send requests to a local port.
use std::{
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    time::SystemTime,
};

use avocado_innertube::server::{File, Reply};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        DefaultBodyLimit, Path, Query, Request, State, WebSocketUpgrade,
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
    backend::Backend,
    instance::Paths,
    player::Handle,
    profiles::Profiles,
    protocol::{Command, Event, Health, ProfileRequest, Storage, View, Welcome},
    shelf::size_of,
    views::{self, For, Views},
};

/// The most that is sent for one range request. Players ask for the rest.
const MAX_RANGE: usize = 1 << 20;
/// A library with very many songs.
const LARGEST_IMPORT: usize = 64 << 20;

pub struct Server {
    pub backend: Arc<Backend>,
    pub player: Handle,
    pub profiles: Arc<Profiles>,
    pub token: String,
    pub build: String,
    pub paths: Paths,
    /// How many windows are connected.
    pub windows: AtomicUsize,
    pub views: Mutex<Views>,
}
impl Server {
    fn views(&self) -> MutexGuard<'_, Views> {
        self.views.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
type Shared = State<Arc<Server>>;

pub fn router(server: Arc<Server>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/command", post(command))
        .route("/events", get(events))
        .route("/youtubei/v1/{*endpoint}", post(innertube))
        .route("/profiles", post(profiles).layer(DefaultBodyLimit::max(LARGEST_IMPORT)))
        .route("/storage", get(storage).delete(clear_storage))
        .route("/view", get(view).put(keep_view))
        .route("/view/{visit}", get(kept_page))
        .route("/videoplayback", get(videoplayback))
        .route("/video", get(video))
        .route("/img/{file}", get(cover))
        .route("/cover/{server}/{id}", get(cover_of_server))
        .layer(middleware::from_fn_with_state(server.clone(), authorize))
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(server)
}

async fn authorize(State(server): Shared, request: Request, next: Next) -> Response {
    let given = request.headers().get(AUTHORIZATION).and_then(|value| value.to_str().ok()).and_then(|value| value.strip_prefix("Bearer "));
    if given == Some(&server.token) { next.run(request).await } else { StatusCode::UNAUTHORIZED.into_response() }
}

async fn health(State(server): Shared) -> Json<Health> {
    Json(Health { build: server.build.clone(), windows: server.windows.load(SeqCst) })
}
async fn command(State(server): Shared, Json(command): Json<Command>) -> StatusCode {
    server.player.send(command);
    StatusCode::NO_CONTENT
}

async fn innertube(State(server): Shared, Path(endpoint): Path<String>, Query(page): Query<For>, body: Bytes) -> Response {
    let mut continuation = None;
    let Reply { status, json } = match serde_json::from_slice(&body) {
        Ok(Value::Object(body)) => {
            continuation = body.get("continuation").and_then(Value::as_str).map(str::to_owned);
            server.backend.post(&endpoint, body).await
        }
        _ => Reply::failure(400, "Request body must be a JSON object.", "INVALID_ARGUMENT"),
    };
    let json = Bytes::from(json.to_string());
    if let Some(visit) = page.visit.filter(|_| status == 200) {
        server.views().keep(visit, continuation, json.clone());
    }
    (StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY), [(CONTENT_TYPE, "application/json")], json).into_response()
}

async fn profiles(State(server): Shared, Json(request): Json<ProfileRequest>) -> Response {
    let before = server.profiles.state().borrow().current.clone();
    // To its end, even if the window goes away meanwhile
    let work = tokio::spawn({
        let server = server.clone();
        async move { server.profiles.obey(request).await }
    });
    let done = work.await.unwrap_or_else(|_| Err("That didn’t work.".into()));
    if server.profiles.state().borrow().current != before {
        // Of the profile before
        *server.views() = Views::default();
    }
    match done {
        Ok(answer) => Json(answer).into_response(),
        Err(reason) => (StatusCode::CONFLICT, Json(Reply::failure(409, &reason, "FAILED_PRECONDITION").json)).into_response(),
    }
}

async fn storage(State(server): Shared) -> Response {
    let measure = move || {
        let kept = server.backend.files();
        // The limit may be a new one
        kept.trim()?;
        let (files, cache_bytes) = kept.count()?;
        let page_bytes = size_of(&server.paths.servers())?;
        std::io::Result::Ok(Storage { files, cache_bytes, page_bytes, profile_bytes: size_of(&server.paths.profile_files())? })
    };
    match tokio::task::spawn_blocking(measure).await {
        Ok(Ok(storage)) => Json(storage).into_response(),
        Ok(Err(error)) => failed(&error),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
fn failed(error: &std::io::Error) -> Response {
    tracing::warn!("The disk: {error}");
    let reply = Reply::failure(500, &format!("The disk reports a problem: {error}."), "INTERNAL");
    (StatusCode::INTERNAL_SERVER_ERROR, Json(reply.json)).into_response()
}
/// Only of songs and videos, and not of the current one.
async fn clear_storage(State(server): Shared) -> Response {
    let current = server.player.now().borrow().song.as_ref().map(|song| song.video_id.clone());
    let clear = move || {
        let current = server.backend.session().and_then(|session| Some(session.kept_of(&current?)));
        server.backend.files().clear(&current.unwrap_or_default())
    };
    match tokio::task::spawn_blocking(clear).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(error)) => failed(&error),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn view(State(server): Shared) -> Json<Welcome> {
    let profiles = server.profiles.state().borrow().clone();
    let view = server.views().view(SystemTime::now()).cloned();
    // It has titles in it
    let view = view.filter(|_| profiles.cover.is_none());
    Json(Welcome { view, start: server.player.now().borrow().preferences.start, profiles })
}
async fn keep_view(State(server): Shared, Json(view): Json<View>) -> StatusCode {
    server.views().update(view);
    StatusCode::NO_CONTENT
}
async fn kept_page(State(server): Shared, Path(visit): Path<u64>) -> Response {
    let kept = server.views().page(visit).filter(|_| server.backend.unlocked().is_some());
    match kept.map(views::parts) {
        Some(Ok(parts)) => Json(parts).into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn cover(Path(file): Path<String>) -> Response {
    let Some(id) = file.strip_suffix(".svg") else { return StatusCode::NOT_FOUND.into_response() };
    let headers = [(CONTENT_TYPE, "image/svg+xml"), (CACHE_CONTROL, "public, max-age=86400")];
    (headers, avocado_library::cover_svg(id)).into_response()
}

#[derive(Deserialize)]
struct Size {
    size: u32,
}
async fn cover_of_server(State(server): Shared, Path((of, id)): Path<(String, String)>, Query(Size { size }): Query<Size>) -> Response {
    let Some(session) = server.backend.unlocked() else { return StatusCode::LOCKED.into_response() };
    let Some(cover) = session.cover(&of, &id, size).await else { return StatusCode::NOT_FOUND.into_response() };
    ([(CONTENT_TYPE, cover.mime_type)], cover.bytes).into_response()
}

#[derive(Deserialize)]
struct Wanted {
    #[serde(default)]
    id: String,
}
async fn videoplayback(State(server): Shared, Query(wanted): Query<Wanted>, headers: HeaderMap) -> Response {
    let Some(session) = server.backend.unlocked() else { return StatusCode::LOCKED.into_response() };
    let Some(file) = session.file(&wanted.id).await else { return StatusCode::NOT_FOUND.into_response() };
    let (len, kind) = (file.len() as usize, file.mime_type().to_owned());
    let range = headers.get(RANGE).and_then(|range| range.to_str().ok());
    let Some((start, end)) = part_of(range, len) else {
        return (StatusCode::RANGE_NOT_SATISFIABLE, [(CONTENT_RANGE, format!("bytes */{len}"))]).into_response();
    };
    let common = [(CONTENT_TYPE, kind), (ACCEPT_RANGES, "bytes".to_owned())];
    let Some(bytes) = read(file, start, end).await else { return StatusCode::BAD_GATEWAY.into_response() };
    if range.is_none() {
        return (common, bytes).into_response();
    }
    (StatusCode::PARTIAL_CONTENT, common, [(CONTENT_RANGE, format!("bytes {start}-{}/{len}", end - 1))], bytes).into_response()
}
/// Composes or waits for what is asked for.
async fn read(file: Arc<dyn File>, start: usize, end: usize) -> Option<Vec<u8>> {
    let read = move || {
        let mut bytes = Vec::with_capacity(end - start);
        while bytes.len() < end - start {
            let part = file.read((start + bytes.len()) as u64, end - start - bytes.len())?;
            if part.is_empty() {
                break;
            }
            bytes.extend(part);
        }
        std::io::Result::Ok(bytes)
    };
    tokio::task::spawn_blocking(read).await.ok()?.ok()
}
/// Always a part.
async fn video(State(server): Shared, Query(wanted): Query<Wanted>, headers: HeaderMap) -> Response {
    let Some(session) = server.backend.unlocked() else { return StatusCode::LOCKED.into_response() };
    if session.video(&wanted.id).await.is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let range = headers.get(RANGE).and_then(|range| range.to_str().ok());
    // The second time, it is looked for anew
    for _ in 0..2 {
        let Some(film) = session.film(&wanted.id).await else { break };
        let len = usize::try_from(film.len()).unwrap_or(usize::MAX);
        let Some((start, end)) = part_of(range.or(Some("bytes=0-")), len) else {
            return (StatusCode::RANGE_NOT_SATISFIABLE, [(CONTENT_RANGE, format!("bytes */{len}"))]).into_response();
        };
        if let Some(bytes) = read(film, start, end).await {
            let kind = [(CONTENT_TYPE, "video/mp4"), (ACCEPT_RANGES, "bytes")];
            return (StatusCode::PARTIAL_CONTENT, kind, [(CONTENT_RANGE, format!("bytes {start}-{}/{len}", end - 1))], bytes)
                .into_response();
        }
    }
    StatusCode::BAD_GATEWAY.into_response()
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
        server.views().opened();
        talk(&server, socket).await;
        let was_last = server.windows.fetch_sub(1, SeqCst) == 1;
        if was_last {
            server.views().closed(SystemTime::now());
        }
        // The process may have nothing left to run for
        server.player.window_closed(was_last);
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
    let profiles = server.profiles.state().borrow().clone();
    let components = server.backend.components().state().borrow().clone();
    let package = server.backend.package().state().borrow().clone();
    let tasks = server.backend.tasks().state().borrow().clone();
    for event in [
        Event::Queue(now.queue),
        Event::Tabs(now.tabs),
        Event::Status(now.status),
        Event::Components(components),
        Event::Package(package),
        Event::Tasks(tasks),
        Event::Preferences(now.preferences),
        // Last: it says whether the window may show anything
        Event::Profiles(profiles),
    ] {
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
