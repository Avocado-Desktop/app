//! The window. It shows what the background process sends, and tells it what to play.
mod actions;
mod assets;
mod blur;
mod net;
mod state;
#[cfg(test)]
mod tests;
mod theme;
mod view;

use std::{path::PathBuf, sync::Arc};

use anyhow::Result;
use avocado_daemon::{client::Client, instance::Paths};
use gpui_kit::{App, AppContext, Bounds, TaskExt, WindowBounds, WindowDecorations, WindowOptions, component::TitleBar, px, size};
use tokio::runtime::Runtime;

use crate::{
    assets::Assets,
    net::Api,
    state::{Prefs, Stores},
    view::Shell,
};

/// Also the name of the desktop entry, which gives the window its icon.
const APP_ID: &str = "avocado";

/// Returns once the window is closed. `runtime` keeps doing the network's work meanwhile.
pub fn run(client: Client, runtime: Runtime) -> Result<()> {
    let api = Api::new(client, runtime.handle().clone())?;
    let prefs = Paths::find()?.config.join("window.json");
    gpui_kit::application().with_assets(Assets).run(move |cx| {
        install(api, prefs, cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1440.), px(900.)), cx))),
            window_min_size: Some(size(px(720.), px(480.))),
            window_decorations: Some(WindowDecorations::Client),
            app_id: Some(APP_ID.into()),
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Shell::new(window, cx))).detach_and_log_err(cx);
        cx.activate(true);
    });
    Ok(())
}

fn install(api: Api, prefs: PathBuf, cx: &mut App) {
    gpui_kit::init(cx);
    if let Err(error) = assets::add_fonts(cx) {
        tracing::warn!("The typefaces could not be loaded: {error:#}");
    }
    cx.set_http_client(Arc::new(api.clone()));
    Stores::install(api, Prefs::load(prefs), cx);
    theme::apply(cx);
    actions::bind_keys(cx);
}
