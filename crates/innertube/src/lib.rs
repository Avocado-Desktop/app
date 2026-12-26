//! The InnerTube format: what YouTube Music's API answers with, and a client for the real one.
mod endpoint;
mod lenient;
mod renderer;
mod response;
pub mod server;
#[cfg(feature = "youtube")]
pub mod youtube;

pub use endpoint::*;
pub use lenient::take_problems;
pub use renderer::*;
pub use response::*;
