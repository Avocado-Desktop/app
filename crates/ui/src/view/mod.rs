//! What is on screen. A renderer in a response names what to draw; these modules decide how.
pub mod dialogs;
mod guide;
mod items;
mod lock;
mod lyrics;
mod menu;
mod nodes;
mod page;
mod parts;
mod player_bar;
mod player_page;
mod profiles;
mod queue;
pub mod settings;
mod shell;
mod slider;
mod tasks;
mod text;
mod top_bar;
mod video;

pub use shell::Shell;
