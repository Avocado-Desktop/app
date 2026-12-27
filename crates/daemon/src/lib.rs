//! The background process: where pages come from, the queue, and playback. The window talks to it through [`client`].
pub mod client;
pub mod instance;
pub mod protocol;

#[cfg(feature = "server")]
mod audio;
#[cfg(feature = "server")]
mod backend;
#[cfg(feature = "server")]
mod components;
#[cfg(feature = "server")]
mod desktop;
#[cfg(feature = "server")]
mod harvest;
#[cfg(feature = "server")]
mod http;
#[cfg(feature = "server")]
mod local;
#[cfg(feature = "server")]
mod overlay;
#[cfg(feature = "server")]
mod package;
#[cfg(feature = "server")]
mod player;
#[cfg(feature = "server")]
mod profiles;
#[cfg(feature = "server")]
mod queue;
#[cfg(feature = "server")]
mod serve;
#[cfg(feature = "server")]
mod server;
#[cfg(feature = "server")]
mod session;
#[cfg(feature = "server")]
mod settings;
#[cfg(feature = "server")]
mod shelf;
#[cfg(feature = "server")]
mod songs;
#[cfg(feature = "server")]
mod store;
#[cfg(feature = "server")]
mod stream;
#[cfg(feature = "server")]
mod tasks;
#[cfg(feature = "server")]
mod views;

#[cfg(feature = "server")]
pub use package::settle;
#[cfg(feature = "server")]
pub use profiles::{Keyring, Site};
#[cfg(feature = "server")]
pub use serve::{Options, serve};
