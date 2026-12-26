//! What is on screen. A renderer in a response names what to draw; these modules decide how.
pub mod dialogs;
mod guide;
mod items;
mod lyrics;
mod menu;
mod nodes;
mod page;
mod parts;
mod player_bar;
mod player_page;
mod queue;
pub mod settings;
mod shell;
mod slider;
mod text;
mod top_bar;

pub use shell::Shell;
