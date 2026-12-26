//! Controls for what is playing, at the bottom of every page.
use avocado_daemon::protocol::{Command, Repeat, SPEEDS};
use gpui_kit::{
    Anchor, AnyElement, App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Render, Role,
    StatefulInteractiveElement, Styled, Transformation, Window,
    base::TestSupportExt,
    component::{
        ActiveTheme,
        button::Button,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div, percentage,
    prelude::FluentBuilder,
    px,
};

use super::{
    menu::{MenuOf, menu_button, thumbs, with_context_menu},
    parts::{Corners, Round, disabled, picture, round, round_with, spinner},
    slider::{Clock, Kind, Slider},
    text::rich,
};
use crate::{
    actions::{send, speed_label, toggle_mute, toggle_player_page, toggle_shuffle},
    assets::icon,
    state::{like_button_of, stores},
    theme::{Metrics, u},
};

pub struct PlayerBar {
    seek: Entity<Slider>,
    volume: Entity<Slider>,
    clock: Entity<Clock>,
    /// In a narrower window, volume, speed, repeat and shuffle fold away behind a button.
    expanded: bool,
    extras_hovered: bool,
    /// Its menu lies outside of the folded part, which must stay for as long.
    choosing_speed: bool,
}
impl PlayerBar {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let stores = stores(cx).clone();
        cx.observe(&stores.player, |_, _, cx| cx.notify()).detach();
        cx.observe(&stores.library, |_, _, cx| cx.notify()).detach();
        cx.observe(&stores.router, |_, _, cx| cx.notify()).detach();
        Self {
            seek: cx.new(|cx| Slider::new(Kind::Seek, cx)),
            volume: cx.new(|cx| Slider::new(Kind::Volume, cx)),
            clock: cx.new(Clock::new),
            expanded: false,
            extras_hovered: false,
            choosing_speed: false,
        }
    }

    fn extras(&self, folds: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let status = stores(cx).player.read(cx).status().clone();
        let quiet = theme.foreground.opacity(0.55);
        let look = Round::of(36., 24.).color(quiet).hover(theme.secondary_hover);
        let silent = status.muted || status.volume == 0.;
        let (repeat, label) = match status.repeat {
            Repeat::None => ("REPEAT", "Repeat off"),
            Repeat::All => ("REPEAT", "Repeat all"),
            Repeat::One => ("REPEAT_ONE", "Repeat one"),
        };
        let repeat_look = if status.repeat == Repeat::None { look } else { look.color(theme.foreground) };
        let shuffle = if status.shuffle { "Shuffle on" } else { "Shuffle off" };
        let shuffle_look = if status.shuffle { look.color(theme.foreground) } else { look };
        let mute = if status.muted { "Unmute" } else { "Mute" };
        let shown = folds || self.extras_hovered || self.volume.read(cx).is_in_use();
        let level = div().w(u(68.)).mr_2().child(self.volume.clone()).when(!shown, |this| this.opacity(0.));
        div()
            .id("extras")
            .flex()
            .items_center()
            .gap_3()
            .on_hover(cx.listener(|this, hovered, _, cx| {
                this.extras_hovered = *hovered;
                cx.notify();
            }))
            .on_click(|_, _, cx| cx.stop_propagation())
            .when(folds, |this| {
                this.absolute().right_10().h_full().gap_2().px_3().bg(theme.status_bar).occlude().on_mouse_down_out(cx.listener(
                    |this, _, _, cx| {
                        this.expanded = this.choosing_speed;
                        cx.notify();
                    },
                ))
            })
            .child(level)
            .child(act(round("mute", if silent { "VOLUME_OFF" } else { "VOLUME_UP" }, mute, look, cx).tooltip(mute), toggle_mute))
            .child(speed_button(status.speed, look, cx.listener(|this, open, _, _| this.choosing_speed = *open), cx))
            .child(act(round("repeat", repeat, label, repeat_look, cx).tooltip(label), |cx| send(Command::CycleRepeat, cx)))
            .child(act(
                round("shuffle", "MUSIC_SHUFFLE", shuffle, shuffle_look, cx).tooltip(shuffle).toggled(status.shuffle),
                toggle_shuffle,
            ))
            .into_any_element()
    }
}
/// Shows the speed, and opens a menu of others.
fn speed_button(speed: f64, look: Round, on_open_change: impl Fn(&bool, &mut Window, &mut App) + 'static, cx: &App) -> impl IntoElement {
    let look = if speed == 1. { look } else { look.color(cx.theme().foreground) };
    let text = div().text_sm().font_weight(FontWeight::MEDIUM).child(format!("{speed}×"));
    let button = round_with("speed", text, "Playback speed", look, cx).w(u(44.)).tooltip("Playback speed");
    let menu = button.dropdown_menu_with_anchor(Anchor::BottomRight, move |popup, _, _| {
        SPEEDS.into_iter().fold(popup, |popup, choice| {
            let item = PopupMenuItem::new(speed_label(choice)).checked(choice == speed);
            popup.item(item.on_click(move |_, _, cx| send(Command::SetSpeed(choice), cx)))
        })
    });
    menu.on_open_change(on_open_change)
}
/// The bar itself is a button as well, which these aren't part of.
fn act(button: Button, run: impl Fn(&mut App) + 'static) -> Button {
    button.on_click(move |_, _, cx| {
        cx.stop_propagation();
        run(cx);
    })
}

impl Render for PlayerBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let metrics = Metrics::of(window, cx);
        let (player, open) = (stores(cx).player.clone(), stores(cx).router.read(cx).watching());
        let player = player.read(cx);
        let Some(item) = player.current().cloned() else { return div().into_any_element() };
        let (playing, waiting, has_next) = (player.is_playing(), player.is_waiting(), player.status().has_next);
        let (narrow, folds) = (metrics.narrow(), metrics.width < 1150.);
        let look = Round::of(36., 24.).hover(theme.secondary_hover);

        let play = if waiting {
            div().flex().items_center().justify_center().size(u(52.)).child(spinner(cx)).into_any_element()
        } else {
            let (kind, name) = if playing { ("PAUSE", "Pause") } else { ("PLAY_ARROW", "Play") };
            let look = Round { size: 52., glyph: 40., ..look };
            act(round("play", kind, name, look, cx).tooltip(name), |cx| send(Command::Toggle, cx)).into_any_element()
        };
        let previous = act(round("previous", "SKIP_PREVIOUS", "Previous", look, cx).tooltip("Previous"), |cx| send(Command::Previous, cx));
        let next = disabled(round("next", "SKIP_NEXT", "Next", look, cx).tooltip("Next"), !has_next);
        let next = act(next, |cx| send(Command::Next, cx));
        let left = div()
            .flex()
            .flex_1()
            .flex_basis(px(0.))
            .items_center()
            .gap(u(if narrow { 8. } else { 12. }))
            .pl_2()
            .child(previous)
            .child(play)
            .child(next)
            .when(!narrow, |this| this.child(self.clock.clone()));

        let rating = like_button_of(item.song.menu.as_deref(), Some(&item.song.video_id));
        let rating = rating.filter(|_| !narrow).map(|button| div().flex().gap(u(2.)).mr_4().children(thumbs(&button, look, true, cx)));
        let byline = item.song.long_byline_text.as_ref().map(|text| rich("byline", [text]));
        let text = div()
            .min_w_0()
            .line_height(u(19.))
            .child(div().truncate().font_weight(FontWeight::MEDIUM).child(item.song.title.plain()))
            .children(byline.map(|text| div().truncate().text_color(theme.muted_foreground).child(text)));
        let art = (!narrow).then(|| {
            let art = picture(item.song.thumbnail.at_least(100.), Corners::Radius(2.), false, cx);
            div().flex_none().size_10().mr_4().child(art)
        });
        let menu = menu_button("menu", MenuOf::Song(item.clone()), Round::of(36., 22.).hover(theme.secondary_hover), cx);
        let buttons = div().flex().flex_none().items_center().ml_2().children(rating).children(menu);
        let middle = div().flex().items_center().min_w_0().max_w(u(metrics.width * 0.5)).px_4().children(art).child(text).child(buttons);

        let expand = folds.then(|| {
            let label = "Show volume, speed, repeat and shuffle";
            let look = look.color(theme.foreground.opacity(0.55));
            round("expand", "CHEVRON_LEFT", label, look, cx).tooltip(label).on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.expanded = true;
                cx.notify();
            }))
        });
        let label = if open { "Close player page" } else { "Open player page" };
        // Points to where the page will go
        let arrow = icon("ARROW_DROP_DOWN", 24.).transform(Transformation::rotate(percentage(if open { 0. } else { 0.5 })));
        let toggle = act(round_with("toggle", arrow, label, look, cx).tooltip(label), toggle_player_page);
        let extras = (!folds || self.expanded).then(|| self.extras(folds, cx));
        let right = div()
            .relative()
            .flex()
            .flex_1()
            .flex_basis(px(0.))
            .h_full()
            .items_center()
            .justify_end()
            .gap_2()
            .pr_1()
            .children(extras)
            .children(expand)
            .child(toggle);

        let bar = div()
            .id("player-bar")
            .test_support()
            .role(Role::Group)
            .aria_label("Player")
            .relative()
            .flex()
            .items_center()
            .w_full()
            .h(u(metrics.player_bar))
            .bg(theme.status_bar)
            .occlude()
            .on_click(|_, _, cx| toggle_player_page(cx))
            .child(left)
            .child(middle)
            .child(right)
            .child(div().absolute().left_0().right_0().top(u(-8.)).child(self.seek.clone()));
        with_context_menu(bar, MenuOf::Song(item))
    }
}
