//! `avocado serve`: puts the parts together, and decides when to stop.
use std::{
    fs,
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, atomic::Ordering::SeqCst},
    time::Duration,
};

use anyhow::{Context, Result};
use avocado_innertube::server::Server as Music;
use tokio::{net::TcpListener, sync::broadcast::error::RecvError, time::sleep};

use crate::{
    backend::Backend,
    components::{Components, MANIFEST},
    desktop::Desktop,
    http::{self, Server},
    instance::{self, Address, Paths},
    player::{Player, QUEUE},
    protocol::{Command, Event},
    server::YouTubeMusic,
    settings::Settings,
    store::Store,
};

/// A window that reconnects has this long before the process counts as unused.
const LINGER: Duration = Duration::from_secs(2);
/// Lets windows hear that this is the end.
const GOODBYE: Duration = Duration::from_millis(200);

/// The only one there is.
const PROFILE: &str = "local";

#[derive(Default)]
pub struct Options {
    /// A fixed address, for other programs or devices. Then it also runs without any window.
    pub listen: Option<SocketAddr>,
    /// Stay out of the tray and the desktop's media controls.
    pub headless: bool,
    /// Instead of YouTube Music, for tests. It needs no components, unless a list is given.
    pub server: Option<Arc<dyn Music>>,
    /// Where the list of components is, instead of what `AVOCADO_COMPONENTS` says.
    pub components: Option<String>,
}

/// Runs until it is told to quit.
pub async fn serve(paths: &Paths, options: Options) -> Result<()> {
    let Some(_lock) = instance::lock(paths)? else {
        tracing::info!("Already running");
        return Ok(());
    };
    let settings = Settings::load(paths.config.join("settings.json"));
    let components = {
        let manifest = options.components.clone().or_else(instance::components).unwrap_or_else(|| MANIFEST.into());
        let needed = options.server.is_none() || options.components.is_some();
        Components::open(paths.components(), needed.then_some(manifest))
    };
    components.start();
    let music = options.server.clone().unwrap_or_else(|| Arc::new(YouTubeMusic::new(components.clone())));
    let store = Arc::new(Store::open(&paths.server(music.id()), &paths.profile(PROFILE))?);
    adopt_queue(paths, &store);
    let backend = Arc::new(Backend::new(music, components, store));
    let player = Player::start(backend.clone(), settings).context("starting the audio thread")?;
    let desktop =
        if options.headless { None } else { Some(Desktop::start(player.clone(), backend.clone(), paths.cache.join("covers")).await) };

    let listener = TcpListener::bind(options.listen.unwrap_or((Ipv4Addr::LOCALHOST, 0).into())).await.context("opening a port")?;
    let address = Address { url: format!("http://{}", listener.local_addr()?), token: format!("{:032x}", rand::random::<u128>()) };
    let server = Arc::new(Server {
        backend,
        player: player.clone(),
        token: address.token.clone(),
        build: instance::build_id(),
        windows: Default::default(),
        views: Default::default(),
    });
    let mut events = player.subscribe();
    let router = http::router(server.clone());
    let serving = tokio::spawn(async move { axum::serve(listener, router).await });
    // Last: whoever reads it expects an answer
    address.write(paths).context("writing down the address")?;
    tracing::info!("Listening on {}", address.url);

    // Without a tray icon, nothing could bring the window back
    let goes_on = || player.now().borrow().preferences.keep_playing && desktop.as_ref().is_some_and(Desktop::has_tray);
    let is_unused = || options.listen.is_none() && server.windows.load(SeqCst) == 0 && !goes_on();
    let stop = stop_signal();
    tokio::pin!(stop);
    let mut stopping = false;
    loop {
        tokio::select! {
            () = &mut stop, if !stopping => {
                stopping = true;
                player.send(Command::Quit);
            }
            () = player.on_window_closed() => {
                sleep(LINGER).await;
                if is_unused() {
                    tracing::info!("The window is closed");
                    player.send(Command::Quit);
                }
            }
            event = events.recv() => match event {
                Ok(Event::Quit) | Err(RecvError::Closed) => break,
                Ok(Event::Show { token }) if server.windows.load(SeqCst) == 0 => {
                    if let Err(error) = instance::open_window(token) {
                        tracing::error!("Opening a window: {error}");
                    }
                }
                Ok(_) | Err(RecvError::Lagged(_)) => {}
            }
        }
    }
    tracing::info!("Stopping");
    Address::remove(paths);
    sleep(GOODBYE).await;
    serving.abort();
    Ok(())
}

/// Before there were profiles, the queue had a file of its own.
fn adopt_queue(paths: &Paths, store: &Store) {
    let file = paths.data.join("queue-live.json");
    let Ok(json) = fs::read(&file) else { return };
    if store.kept(QUEUE).is_none() {
        store.keep(QUEUE, Some(&json));
    }
    if let Err(error) = fs::remove_file(&file) {
        tracing::warn!("{}: {error}", file.display());
    }
}

async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
