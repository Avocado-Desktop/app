//! Pictures and typefaces that ship inside the program.
use std::borrow::Cow;

use anyhow::Result;
use gpui_kit::{App, AssetSource, SharedString, Styled, component::Icon, rems};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../../assets"]
#[include = "icons/*.svg"]
#[include = "fonts/*.ttf"]
#[include = "icon.svg"]
struct Embedded;

/// Ours, then the components' own.
pub struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match path.strip_prefix("avocado/").and_then(Embedded::get) {
            Some(file) => Ok(Some(file.data)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}

pub fn add_fonts(cx: &App) -> Result<()> {
    let fonts = Embedded::iter().filter(|path| path.ends_with(".ttf"));
    cx.text_system().add_fonts(fonts.filter_map(|path| Embedded::get(&path)).map(|file| file.data).collect())
}

/// Other names the API uses for the same pictures.
const ALIASES: &[(&str, &str)] = &[
    ("CHEVRON_DOWN", "EXPAND"),
    ("SHUFFLE_FILLED", "MUSIC_SHUFFLE"),
    ("MUSIC_NEW_RELEASE", "ALBUM"),
    ("FAVORITE", "LIKE"),
    ("UNFAVORITE", "LIKE_ON"),
    ("BOOKMARK_BORDER", "TAB_BOOKMARK"),
    ("BOOKMARK", "TAB_BOOKMARK_ON"),
    ("INFO", "INFO_OUTLINE"),
    ("PLAYLIST_ADD", "ADD_TO_PLAYLIST"),
    ("LIBRARY_ADD", "TAB_BOOKMARK"),
    ("LIBRARY_SAVED", "TAB_BOOKMARK_ON"),
];

/// The picture for an `iconType`, if there is one.
pub fn find_icon(kind: &str, size: f32) -> Option<Icon> {
    let name = ALIASES.iter().find(|(alias, _)| *alias == kind).map_or(kind, |(_, name)| name);
    let path = format!("icons/{}.svg", name.to_ascii_lowercase());
    Embedded::get(&path)?;
    Some(Icon::default().path(format!("avocado/{path}")).size(rems(size / 16.)).flex_none())
}
/// One that is known to exist.
pub fn icon(kind: &'static str, size: f32) -> Icon {
    find_icon(kind, size).unwrap_or_else(|| panic!("no picture named {kind}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_lead_to_pictures() {
        for (alias, _) in ALIASES {
            assert!(find_icon(alias, 24.).is_some(), "{alias}");
        }
        assert!(find_icon("SOMETHING_NEW", 24.).is_none());
    }
}
