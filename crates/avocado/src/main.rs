//! One program, two processes: the window, and the background process it plays through.
use std::{
    fs::{self, File},
    net::SocketAddr,
    sync::Mutex,
};

use anyhow::{Context, Result};
use avocado_daemon::instance::{self, Paths};
use clap::{Parser, Subcommand};
use tracing_subscriber::{
    EnvFilter, Layer,
    filter::{LevelFilter, Targets},
    layer::SubscriberExt,
    util::SubscriberInitExt,
};

/// A music player for YouTube Music, or anything that speaks its format.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Option<Task>,
}
#[derive(Subcommand)]
enum Task {
    /// Runs the background process: the backend, playback, the tray icon and media keys. The window starts it by itself.
    Serve {
        /// Listen on this address instead of a random local port, and keep running without a window.
        #[arg(long, value_name = "ADDRESS")]
        listen: Option<SocketAddr>,
        /// Stay out of the tray and the desktop's media controls.
        #[arg(long)]
        headless: bool,
    },
}

fn main() -> Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn,avocado=info"));
    let cli = Cli::parse();
    // The window plays videos, and the background process reads songs on many threads
    avocado_ui::share_memory();
    let paths = Paths::find()?;
    let everything = tracing_subscriber::fmt::layer().with_writer(std::io::stderr).with_filter(filter);
    let sign_in = cli.command.is_some().then(|| sign_in_log(&paths)).flatten();
    let sign_in = sign_in.map(|file| {
        let only = Targets::new().with_target("avocado_innertube::youtube::account", LevelFilter::INFO);
        tracing_subscriber::fmt::layer().with_ansi(false).with_target(false).with_writer(Mutex::new(file)).with_filter(only)
    });
    tracing_subscriber::registry().with(everything).with(sign_in).init();
    if cli.command.is_none() {
        avocado_daemon::settle();
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().context("starting the async runtime")?;
    match cli.command {
        Some(Task::Serve { listen, headless }) => {
            let keyring = Some(avocado_daemon::Keyring::System);
            runtime.block_on(avocado_daemon::serve(&paths, avocado_daemon::Options { listen, headless, keyring, ..Default::default() }))
        }
        None => {
            let (client, health) = runtime.block_on(instance::connect(&paths))?;
            if health.windows > 0 {
                return runtime.block_on(client.send(&avocado_daemon::protocol::Command::Show { token: activation_token() }));
            }
            avocado_ui::run(client, runtime)
        }
    }
}

/// It is worth nothing to who has no Google profile, so it isn't worth an error either.
fn sign_in_log(paths: &Paths) -> Option<File> {
    let file = paths.sign_in_log();
    fs::create_dir_all(file.parent()?).ok()?;
    File::options().create(true).append(true).open(file).ok()
}
/// From whatever started this process. It allows the open window to take the focus.
fn activation_token() -> Option<String> {
    std::env::var("XDG_ACTIVATION_TOKEN").ok()
}
