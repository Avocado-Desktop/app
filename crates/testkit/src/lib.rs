//! For tests only: a music service that needs no network. Everything in it is invented, and it can be heard.

mod catalog;
pub mod google;
mod lyrics;
mod pages;
mod seed;
mod song;
pub mod subsonic;
mod synth;
mod taste;

pub use catalog::{Catalog, ENDPOINTS};
pub use song::Song;

/// 20 seconds with 10 frames in each, which get brighter one by one. Made with ffmpeg the way YouTube makes its videos.
pub const VIDEO: &[u8] = include_bytes!("video.mp4");
