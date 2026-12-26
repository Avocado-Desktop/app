//! `avocado serve`: puts the parts together, and decides when to stop.
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, atomic::Ordering::SeqCst},
    time::Duration,
};

use anyhow::{Context, Result};
use tokio::{net::TcpListener, sync::broadcast::error::RecvError, time::sleep};

use crate::{
    backend::Backend,
    components::{Components, MANIFEST},
    desktop::Desktop,
    http::{self, Server},
    instance::{self, Address, Paths},
    player::Player,
    protocol::{Command, Event, Source},
    settings::Settings,
};

/// A window that reconnects has this long before the process counts as unused.
const LINGER: Duration = Duration::from_secs(2);
/// Lets windows hear that this is the end.
const GOODBYE: Duration = Duration::from_millis(200);

#[derive(Debug, Default)]
pub struct Options {
    /// A fixed address, for other programs or devices. Then it also runs without any window.
    pub listen: Option<SocketAddr>,
    /// Stay out of the tray and the desktop's media controls.
    pub headless: bool,
    /// Instead of what `AVOCADO_SOURCE` says.
    pub source: Option<Source>,
    /// Where the list of components is, instead of what `AVOCADO_COMPONENTS` says.
    pub components: Option<String>,
}

/// Runs until it is told to quit.
pub async fn serve(paths: &Paths, options: Options) -> Result<()> {
    let Some(_lock) = instance::lock(paths)? else {
        tracing::info!("Already running");
        return Ok(());
    };
    let source = options.source.map_or_else(instance::source, Ok)?;
    let settings = Settings::load(paths.config.join("settings.json"));
    let backend = {
        let manifest = options.components.clone().or_else(instance::components).unwrap_or_else(|| MANIFEST.into());
        let components = Components::open(paths.components(), (source != Source::Catalog).then_some(manifest));
        components.start();
        Arc::new(Backend::new(paths, source, components))
    };
    let queue = paths.data.join(format!("queue-{source}.json"));
    let player = Player::start(backend.clone(), settings, queue).context("starting the audio thread")?;
    let desktop =
        if options.headless { None } else { Some(Desktop::start(player.clone(), backend.clone(), paths.cache.join("covers")).await) };

    let listener = TcpListener::bind(options.listen.unwrap_or((Ipv4Addr::LOCALHOST, 0).into())).await.context("opening a port")?;
    let address = Address { url: format!("http://{}", listener.local_addr()?), token: format!("{:032x}", rand::random::<u128>()) };
    let server = Arc::new(Server {
        backend,
        player: player.clone(),
        token: address.token.clone(),
        build: instance::build_id(),
        source,
        windows: Default::default(),
        views: Default::default(),
    });
    let mut events = player.subscribe();
    let router = http::router(server.clone());
    let serving = tokio::spawn(async move { axum::serve(listener, router).await });
    // Last: whoever reads it expects an answer
    address.write(paths).context("writing down the address")?;
    tracing::info!("Listening on {} with {source}", address.url);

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
