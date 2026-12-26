//! The invented music catalog, served in the format of YouTube Music.

mod art;
mod build;
mod catalog;
mod library;
mod lyrics;
mod pages;
mod seed;
mod song;
mod strings;
mod synth;
mod token;

pub use art::cover_svg;
pub use catalog::{Catalog, ENDPOINTS};
pub use song::Song;
pub use token::{decode_token, encode_token};
