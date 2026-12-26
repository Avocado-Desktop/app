//! Pages of what the listener has. Whoever answers a request gathers the contents first.

mod actions;
mod collection;
mod guide;
mod next;
mod playlist;

pub use actions::{add_to_playlist_options, share_panel};
pub use collection::{Collection, collection};
pub use guide::guide;
pub use next::{Tabs, automix, page, queue_datas, queue_tab, save_chip};
pub use playlist::{description, header_page, playlist, size};
