//! Colours, type and the measures that depend on the window's width.
use avocado_daemon::protocol::Color;
use gpui_kit::{
    App, FontWeight, Hsla, Rems, Styled, Window,
    component::{ActiveTheme, Theme, ThemeMode, window_paddings},
    hsla, px, rems, rgb, rgba,
};

use crate::state::stores;

pub const DISPLAY: &str = "Schibsted Grotesk";
pub const TOP_BAR: f32 = 64.;
pub const RAIL: f32 = 72.;
const GUIDE: f32 = 240.;

/// Pixels at the default text size.
pub fn u(pixels: f32) -> Rems {
    rems(pixels / 16.)
}

pub fn apply(cx: &mut App) {
    let white = |alpha: f32| hsla(0., 0., 1., alpha);
    let color = |hex: u32| Hsla::from(rgb(hex));
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.font_family = "Roboto".into();
        theme.font_size = px(16.);
        theme.radius = px(4.);
        theme.radius_lg = px(8.);
        theme.background = color(0x030303);
        theme.foreground = white(1.);
        theme.muted = white(0.1);
        theme.muted_foreground = white(0.7);
        theme.border = white(0.1);
        theme.input = white(0.2);
        theme.ring = color(0xd8fc05);
        theme.caret = white(1.);
        theme.selection = Hsla::from(rgba(0xd8fc054d));
        // The lime
        theme.primary = color(0xd8fc05);
        theme.primary_hover = color(0xe2fd3c);
        theme.primary_active = color(0xc4e600);
        theme.primary_foreground = color(0x030303);
        // Quiet fills on top of the page
        theme.secondary = white(0.1);
        theme.secondary_hover = white(0.2);
        theme.secondary_active = white(0.25);
        theme.secondary_foreground = white(1.);
        theme.accent = white(0.1);
        theme.accent_foreground = white(1.);
        theme.list_hover = white(0.05);
        theme.list_active = white(0.1);
        // Menus, then the player bar and dialogs
        theme.popover = color(0x282828);
        theme.popover_foreground = white(1.);
        theme.status_bar = color(0x212121);
        theme.status_bar_border = white(0.1);
        theme.title_bar = color(0x030303);
        theme.title_bar_border = white(0.1);
        theme.window_border = white(0.15);
        theme.sidebar = color(0x030303);
        theme.sidebar_border = white(0.1);
        theme.scrollbar = gpui_kit::transparent_black();
        theme.scrollbar_thumb = white(0.3);
        theme.scrollbar_thumb_hover = white(0.5);
        theme.switch = white(0.2);
        theme.skeleton = white(0.1);
        theme.drop_target = color(0xd8fc05);
        theme.drag_border = color(0xd8fc05);
        theme.overlay = hsla(0., 0., 0., 0.6);
    });
}

/// Each is dark enough for white text on it.
pub fn color_of(color: Color) -> Hsla {
    Hsla::from(rgb(match color {
        Color::Green => 0x15803d,
        Color::Blue => 0x2563eb,
        Color::Violet => 0x7c3aed,
        Color::Pink => 0xbe185d,
        Color::Red => 0xb91c1c,
        Color::Orange => 0xc2410c,
    }))
}

/// Behind something drawn over a picture.
pub fn scrim() -> Hsla {
    hsla(0., 0., 0., 0.6)
}
/// The light button that stands out most.
pub fn solid(cx: &App) -> Hsla {
    cx.theme().foreground.opacity(0.95)
}

pub trait Typography: Styled + Sized {
    /// The typeface of titles.
    fn display(self, size: f32) -> Self {
        self.font_family(DISPLAY).font_weight(FontWeight::BOLD).text_size(u(size))
    }
}
impl<T: Styled> Typography for T {}

/// What the width of the window decides.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub width: f32,
    pub height: f32,
    /// The sidebar shows pictures with small names.
    pub mini: bool,
    pub guide: f32,
    /// Free space beside a page.
    pub gutter: f32,
    pub small_columns: usize,
    pub small_gap: f32,
    pub player_bar: f32,
}
impl Metrics {
    pub fn of(window: &Window, cx: &App) -> Self {
        let (size, frame) = (window.viewport_size(), window_paddings(window));
        let width = (size.width - frame.left - frame.right).as_f32();
        let height = (size.height - frame.top - frame.bottom).as_f32();
        Self::new(width, height, stores(cx).prefs.read(cx).mini_guide)
    }
    fn new(width: f32, height: f32, mini: bool) -> Self {
        let mini = mini || width < 1150.;
        Self {
            width,
            height,
            mini,
            guide: if mini { RAIL } else { GUIDE },
            gutter: if width < 1150. { 56. } else { 100. },
            small_columns: match width {
                1800.0.. => 9,
                1578.0.. => 8,
                1364.0.. => 7,
                1150.0.. => 6,
                760.0.. => 5,
                _ => 4,
            },
            small_gap: if width < 1364. { 16. } else { 24. },
            player_bar: if width < 936. { 64. } else { 72. },
        }
    }
    /// Too narrow for two columns.
    pub fn narrow(&self) -> bool {
        self.width < 936.
    }
    /// Search results are a centred column.
    pub fn search_gutter(&self) -> f32 {
        ((self.width - self.guide - 860.) / 2.).max(16.)
    }
}
