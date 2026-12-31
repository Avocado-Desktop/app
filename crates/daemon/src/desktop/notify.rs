//! Says which song has started, for those who want to know.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use reqwest::Client;
use tokio::sync::watch;
use zbus::{Connection, Variant, proxy};

use super::mpris;
use crate::{
    backend::Backend,
    instance::{app_id, write_atomically},
    player::Now,
    queue::Song,
};

/// Rather without a cover than late.
const COVER_TIMEOUT: Duration = Duration::from_secs(3);

#[proxy(
    interface = "org.freedesktop.Notifications",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
trait Notifications {
    #[expect(clippy::too_many_arguments, reason = "the specification has them")]
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[&str],
        hints: HashMap<&str, Variant<'_>>,
        expire_timeout: i32,
    ) -> zbus::Result<u32>;
    fn close_notification(&self, id: u32) -> zbus::Result<()>;
}

pub async fn run(bus: Connection, mut now: watch::Receiver<Now>, backend: Arc<Backend>, covers: PathBuf) {
    let Ok(desktop) = NotificationsProxy::new(&bus).await else { return };
    let Ok(http) = Client::builder().timeout(COVER_TIMEOUT).build() else { return };
    let (mut told, mut last) = (None, 0);
    loop {
        let (song, wanted) = {
            let now = now.borrow_and_update();
            // Buffering is over once it is heard
            let heard = now.status.playing && !now.status.buffering && !now.status.loading;
            (now.song.clone().filter(|_| heard), now.preferences.notify)
        };
        if let Some(song) = song.filter(|song| told != Some(song.id)) {
            told = Some(song.id);
            if wanted {
                match tell(&desktop, &http, &song, &backend, &covers, last).await {
                    Ok(id) => last = id,
                    Err(error) => tracing::warn!("The notification about a song: {error}"),
                }
            }
        }
        if now.changed().await.is_err() {
            return;
        }
    }
}

async fn tell(
    desktop: &NotificationsProxy<'_>,
    http: &Client,
    song: &Song,
    backend: &Backend,
    covers: &Path,
    last: u32,
) -> zbus::Result<u32> {
    let mut hints = HashMap::from([
        ("desktop-entry", Variant::from(app_id())),
        // Not worth keeping, since the next one is about another song
        ("transient", Variant::from(true)),
        ("urgency", Variant::from(0u8)),
    ]);
    if let Some(cover) = cover(http, song, backend, covers).await {
        hints.insert("image-path", Variant::from(cover));
    }
    let body = escape(&song.text("longBylineText"));
    // The last one goes, so they don't pile up. Not by replacing it: once it has expired, Plasma wouldn't show the new one either
    if last != 0 {
        // Some desktops object if it is gone already
        let _ = desktop.close_notification(last).await;
    }
    desktop.notify("Avocado", 0, app_id(), &song.text("title"), &body, &[], hints, -1).await
}
/// As a local file, the only kind that all desktops show.
async fn cover(http: &Client, song: &Song, backend: &Backend, covers: &Path) -> Option<String> {
    let url = mpris::cover(song.cover(), backend, covers).await?;
    if url.starts_with("file:") {
        return Some(url);
    }
    let answer = http.get(url).send().await.ok()?.error_for_status().ok()?;
    let file = covers.join("notified");
    write_atomically(&file, &answer.bytes().await.ok()?).ok()?;
    url::Url::from_file_path(file).ok().map(Into::into)
}
/// The body may have markup.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
