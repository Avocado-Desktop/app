//! Where music comes from.
mod subsonic;
mod youtube;

pub use subsonic::{Client, Cover, Fault, Login, Starred, Subsonic, Tried};
pub use youtube::YouTubeMusic;
