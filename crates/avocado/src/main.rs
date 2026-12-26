//! One program, two processes: the window, and the background process it plays through.
use std::net::SocketAddr;

use anyhow::{Context, Result};
use avocado_daemon::instance::{self, Paths};
use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

/// A music player for YouTube Music, or anything that speaks its format.
///
/// AVOCADO_SOURCE chooses where the music comes from: live (YouTube Music, the default), catalog (invented) or fixtures
/// (recorded).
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
    /// Records signed-out responses of YouTube Music, to be replayed with AVOCADO_SOURCE=fixtures.
    Capture {
        /// What to search for.
        #[arg(default_value = "daft punk")]
        query: Vec<String>,
    },
}

fn main() -> Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn,avocado=info"));
    tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr).init();
    let cli = Cli::parse();
    let paths = Paths::find()?;
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().context("starting the async runtime")?;
    match cli.command {
        Some(Task::Serve { listen, headless }) => {
            runtime.block_on(avocado_daemon::serve(&paths, avocado_daemon::Options { listen, headless, ..Default::default() }))
        }
        Some(Task::Capture { query }) => runtime.block_on(avocado_daemon::capture::capture(&paths, &query.join(" "))).map(drop),
        None => {
            let (client, health) = runtime.block_on(instance::connect(&paths))?;
            if health.windows > 0 {
                return runtime.block_on(client.send(&avocado_daemon::protocol::Command::Show { token: activation_token() }));
            }
            avocado_ui::run(client, runtime)
        }
    }
}

/// From whatever started this process. It allows the open window to take the focus.
fn activation_token() -> Option<String> {
    std::env::var("XDG_ACTIVATION_TOKEN").ok()
}
