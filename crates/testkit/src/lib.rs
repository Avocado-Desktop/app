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
