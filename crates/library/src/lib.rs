//! What a listener collects, and the pages that show it, in the format of YouTube Music. No I/O: whoever has the songs hands them in.

mod art;
pub mod build;
mod marks;
mod model;
pub mod pages;
mod request;
pub mod strings;
mod token;

pub use art::{cover_svg, drawn};
pub use marks::{LikeStatus, Marks};
pub use model::{Album, Artist, LIKED_ID, Link, Playlist, PlaylistKind, Song};
pub use request::{PlaylistAction, Request, Target};
pub use token::{decode_token, encode_token, token_field};
