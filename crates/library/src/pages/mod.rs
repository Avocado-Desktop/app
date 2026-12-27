//! Pages of what the listener has. Whoever answers a request gathers the contents first.

mod actions;
mod album;
mod artist;
mod collection;
mod guide;
mod lyrics;
mod next;
mod playlist;
mod search;

pub use actions::{add_to_playlist_options, share_panel};
pub use album::album;
pub use artist::{Portrait, artist};
pub use collection::{Collection, collection};
pub use guide::guide;
pub use lyrics::{Line, plain_lyrics, timed_lyrics};
pub use next::{Tabs, automix, page, queue_datas, queue_tab, save_chip};
pub use playlist::{description, header_page, playlist, size};
pub use search::{Results, search, search_filter, suggestions};
