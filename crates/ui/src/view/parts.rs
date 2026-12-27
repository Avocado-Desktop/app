//! Small pieces that every view is made of.
use std::time::Duration;

use avocado_daemon::protocol::Command;
use avocado_innertube::{
    Endpoint, MusicInlineBadgeRenderer, MusicPlayButtonRenderer, MusicThumbnailRenderer, Renderer, TextBadgeRenderer, WatchEndpoint,
};
use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, ElementId, FontFeatures, FontWeight, Hsla, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, RenderOnce, SharedString, Styled, StyledImage, Window,
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        spinner::Spinner,
    },
    div, img,
    prelude::FluentBuilder,
    px, relative, rgba,
};

use crate::{
    actions::{dispatch, send},
    assets::{find_icon, icon},
    state::stores,
    theme::{scrim, solid, u},
};

type Build = Box<dyn FnOnce(&mut Window, &mut App) -> AnyElement>;
/// Built once its place in the tree is known. Anything that keeps state by its id needs this: the same id can be used
/// again elsewhere on a page.
#[derive(IntoElement)]
pub struct Later(Build);
pub fn later(build: impl FnOnce(&mut Window, &mut App) -> AnyElement + 'static) -> AnyElement {
    Later(Box::new(build)).into_any_element()
}
impl RenderOnce for Later {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        (self.0)(window, cx)
    }
}

/// How a round button without a name looks.
#[derive(Clone, Copy)]
pub struct Round {
    pub size: f32,
    pub glyph: f32,
    pub color: Option<Hsla>,
    pub fill: Option<Hsla>,
    pub hover: Option<Hsla>,
}
impl Default for Round {
    fn default() -> Self {
        Self { size: 40., glyph: 24., color: None, fill: None, hover: None }
    }
}
impl Round {
    pub fn of(size: f32, glyph: f32) -> Self {
        Self { size, glyph, ..Self::default() }
    }
    pub fn color(self, color: Hsla) -> Self {
        Self { color: Some(color), ..self }
    }
    pub fn fill(self, fill: Hsla) -> Self {
        Self { fill: Some(fill), ..self }
    }
    pub fn hover(self, hover: Hsla) -> Self {
        Self { hover: Some(hover), ..self }
    }
}

pub fn round(id: impl Into<ElementId>, kind: &'static str, label: impl Into<SharedString>, look: Round, cx: &App) -> Button {
    round_with(id, icon(kind, look.glyph), label, look, cx)
}
pub fn round_with(id: impl Into<ElementId>, glyph: impl IntoElement, label: impl Into<SharedString>, look: Round, cx: &App) -> Button {
    let theme = cx.theme();
    let color = look.color.unwrap_or(theme.foreground);
    let hover = look.hover.unwrap_or(theme.secondary);
    colored(id, look.fill.unwrap_or(gpui_kit::transparent_black()), hover, color, cx)
        .with_size(px(look.size))
        .rounded(px(look.size / 2.))
        .p_0()
        .child(glyph)
        .size(u(look.size))
        .accessibility_label(label)
}

pub fn colored(id: impl Into<ElementId>, fill: Hsla, hover: Hsla, color: Hsla, cx: &App) -> Button {
    let variant = ButtonCustomVariant::new(cx).foreground(color).hover(hover).hover_foreground(color).active(hover);
    // The variant would only take a fifth of its own colour
    Button::new(id).custom(variant).bg(fill)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Pill {
    Filled,
    /// The one that stands out.
    Solid,
    Outline,
    Text,
    /// Lime, for subscribing.
    Accent,
    /// For what can't be undone.
    Danger,
}
/// One that is named by the text on it.
pub fn text_pill(id: impl Into<ElementId>, look: Pill, text: impl Into<SharedString>, cx: &App) -> Button {
    let text = text.into();
    pill(id, look, cx).accessibility_label(text.clone()).child(text)
}
pub fn pill(id: impl Into<ElementId>, look: Pill, cx: &App) -> Button {
    let theme = cx.theme();
    let none = gpui_kit::transparent_black();
    let (fill, hover, color) = match look {
        Pill::Filled => (theme.secondary, theme.secondary_hover, theme.foreground),
        Pill::Solid => (solid(cx), theme.foreground.opacity(0.85), theme.background),
        Pill::Outline | Pill::Text => (none, theme.secondary, theme.foreground),
        Pill::Accent => (none, theme.primary.opacity(0.15), theme.primary),
        Pill::Danger => (theme.danger, theme.danger_hover, theme.danger_foreground),
    };
    colored(id, fill, hover, color, cx)
        .rounded(px(18.))
        .h_9()
        .px_4()
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .when(look == Pill::Outline, |this| this.border_1().border_color(theme.secondary_hover))
        .when(look == Pill::Accent, |this| this.border_1().border_color(theme.primary))
}

pub fn spinner(cx: &App) -> Spinner {
    Spinner::new().color(cx.theme().foreground).with_size(px(28.))
}

/// Digits of one width, so that a running clock stands still.
pub fn tabular<E: Styled>(element: E) -> E {
    element.font_features(FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])))
}
pub fn clock(seconds: f64) -> String {
    let seconds = seconds.max(0.) as u64;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Corners {
    Radius(f32),
    Circle,
}
pub fn is_circle(thumbnail: Option<&MusicThumbnailRenderer>) -> bool {
    thumbnail.and_then(|t| t.thumbnail_crop.as_deref()) == Some("MUSIC_THUMBNAIL_CROP_CIRCLE")
}
/// Fills its parent, which sets the size.
pub fn thumbnail(data: &MusicThumbnailRenderer, radius: f32, cx: &App) -> AnyElement {
    let whole = data.thumbnail_scale.as_deref() == Some("MUSIC_THUMBNAIL_SCALE_ASPECT_FIT");
    let corners = if is_circle(Some(data)) { Corners::Circle } else { Corners::Radius(radius) };
    picture(data.thumbnail.at_least(200.), corners, whole, cx)
}
pub fn picture(url: Option<&str>, corners: Corners, whole: bool, cx: &App) -> AnyElement {
    let fill = cx.theme().secondary;
    let shape = move |element: gpui_kit::Div| match corners {
        Corners::Circle => element.rounded_full(),
        Corners::Radius(radius) => element.rounded(u(radius)),
    };
    let blank = move || shape(div().size_full().bg(fill)).into_any_element();
    let Some(url) = url else { return blank() };
    let picture = img(stores(cx).api.client().absolute(url))
        .size_full()
        .object_fit(if whole { ObjectFit::Contain } else { ObjectFit::Cover })
        .map(|this| match corners {
            Corners::Circle => this.rounded_full(),
            Corners::Radius(radius) => this.rounded(u(radius)),
        })
        .with_loading(blank)
        .with_fallback(blank);
    picture.into_any_element()
}

/// Bars that move while its song plays.
fn equalizer(color: Hsla) -> impl IntoElement {
    let bar = move |name: &'static str, millis: u64| {
        let motion = Animation::new(Duration::from_millis(millis)).repeat().with_max_fps(15.);
        div().w(u(3.)).bg(color).with_animation(name, motion, |bar, t| bar.h(relative(0.25 + 0.75 * (1. - (2. * t - 1.).abs()))))
    };
    div().flex().items_end().gap(u(2.)).h(u(14.)).child(bar("a", 1800)).child(bar("b", 1200)).child(bar("c", 1500))
}

pub struct PlayLook {
    pub size: f32,
    pub fill: Hsla,
    pub color: Hsla,
    /// Over a picture: shows moving bars while playing, and the pause sign only under the pointer.
    pub overlay: bool,
}
impl PlayLook {
    pub fn overlay(size: f32, fill: Hsla, cx: &App) -> Self {
        Self { size, fill, color: cx.theme().foreground, overlay: true }
    }
}
/// What a play button starts. The header of one's own playlist leaves it out: the button then plays the playlist being shown.
fn starts(data: &MusicPlayButtonRenderer, cx: &App) -> Option<Endpoint> {
    data.play_navigation_endpoint.clone().or_else(|| {
        let playlist_id = stores(cx).router.read(cx).place().playlist_id()?;
        Some(Endpoint::WatchPlaylist(WatchEndpoint { playlist_id: Some(playlist_id.into()), ..Default::default() }))
    })
}
pub fn is_current(data: &MusicPlayButtonRenderer, cx: &App) -> bool {
    stores(cx).player.read(cx).matches(starts(data, cx).as_ref())
}
pub fn play_button(id: impl Into<ElementId>, data: &MusicPlayButtonRenderer, look: PlayLook, cx: &App) -> AnyElement {
    let endpoint = starts(data, cx);
    let current = is_current(data, cx);
    let playing = current && stores(cx).player.read(cx).is_playing();
    let spoken = if playing { &data.accessibility_pause_data } else { &data.accessibility_play_data };
    let label = spoken.as_ref().map(|a| a.accessibility_data.label.clone()).filter(|label| !label.is_empty());
    let label = label.unwrap_or_else(|| if playing { "Pause" } else { "Play" }.into());
    let kind = if playing { "PAUSE" } else { "PLAY_ARROW" };
    let glyph = if look.size >= 64. { 28. } else { 24. };
    let look_of =
        Round::of(look.size, glyph).fill(look.fill).color(look.color).hover(if look.overlay { look.fill } else { look.fill.opacity(0.9) });
    let button = round(id, kind, label, look_of, cx).on_click(move |_, window, cx| {
        cx.stop_propagation();
        if current {
            send(Command::Toggle, cx);
        } else if let Some(endpoint) = &endpoint {
            dispatch(endpoint, None, window, cx);
        }
    });
    if !(playing && look.overlay) {
        return button.into_any_element();
    }
    let bars = div().absolute().inset_0().flex().items_center().justify_center();
    div()
        .relative()
        .group("play")
        .child(div().opacity(0.).group_hover("play", |s| s.opacity(1.)).child(button))
        .child(bars.child(equalizer(look.color)).group_hover("play", |s| s.opacity(0.)))
        .into_any_element()
}

pub fn has_badges(badges: &[Renderer]) -> bool {
    badges.iter().any(|badge| match badge {
        Renderer::MusicInlineBadgeRenderer(badge) => find_icon(&badge.icon.icon_type, 16.).is_some(),
        Renderer::TextBadgeRenderer(_) | Renderer::LiveBadgeRenderer(_) => true,
        _ => false,
    })
}
/// The marks before a line of text, such as E for explicit.
pub fn badges(badges: &[Renderer]) -> impl IntoElement + use<> {
    let badges = badges.iter().filter_map(|badge| match badge {
        Renderer::MusicInlineBadgeRenderer(badge) => inline_badge(badge),
        Renderer::TextBadgeRenderer(badge) => Some(text_badge(badge)),
        Renderer::LiveBadgeRenderer(badge) => Some(text_badge(&TextBadgeRenderer { label: badge.label.clone(), ..Default::default() })),
        _ => None,
    });
    div().flex().flex_none().items_center().gap_1().children(badges.collect::<Vec<_>>())
}
fn inline_badge(badge: &MusicInlineBadgeRenderer) -> Option<AnyElement> {
    let kind = &badge.icon.icon_type;
    Some(find_icon(kind, if kind == "KEEP" { 12. } else { 16. })?.into_any_element())
}
fn text_badge(badge: &TextBadgeRenderer) -> AnyElement {
    let argb = |color: u32| Hsla::from(rgba(color.rotate_left(8)));
    div()
        .px_1()
        .py(u(1.))
        .rounded(u(2.))
        .text_size(u(10.))
        .line_height(u(14.))
        .font_weight(FontWeight::MEDIUM)
        .bg(argb(badge.background_color.unwrap_or(0x1aff_ffff)))
        .text_color(argb(badge.text_color.unwrap_or(0xffff_ffff)))
        .child(badge.label.plain())
        .into_any_element()
}

/// Said in place of something that isn't there.
pub fn nothing_here(text: impl Into<SharedString>, cx: &App) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_4()
        .py_12()
        .text_center()
        .child(div().text_color(cx.theme().muted_foreground).child(text.into()))
}

/// Over a picture, while its row or card is under the pointer.
pub fn veil() -> Hsla {
    scrim()
}

pub fn disabled(button: Button, disabled: bool) -> Button {
    button.disabled(disabled).when(disabled, |this| this.opacity(0.3))
}

#[cfg(test)]
mod tests {
    use super::clock;

    #[test]
    fn a_clock_shows_hours_only_if_there_are_any() {
        assert_eq!([0., 59.9, 754., 10_716.].map(clock), ["0:00", "0:59", "12:34", "2:58:36"]);
    }
}
