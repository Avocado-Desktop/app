//! The sidebar, in two forms: names beside pictures, or a narrow rail.
use avocado_daemon::protocol::Command;
use avocado_innertube::{GuideEntryRenderer, GuideResponse, GuideSectionRenderer, Renderer};
use gpui_kit::{
    AnyElement, App, Context, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, Render, Role,
    StatefulInteractiveElement, Styled, Window, base::TestSupportExt, component::ActiveTheme, div, prelude::FluentBuilder, px, relative,
};
use serde_json::json;

use super::{
    nodes::button,
    parts::{Round, badges, has_badges, round},
    settings,
    text::rich,
};
use crate::{
    actions::{dispatch, send},
    assets::find_icon,
    state::{LibraryEvent, Place, ProfilesEvent, stores, toast},
    theme::{Metrics, TOP_BAR, u},
};

/// A picture and a name, which are beside each other or, on the rail, on top of each other.
pub fn entry_row(
    id: ElementId,
    picture: Option<AnyElement>,
    name: String,
    mini: bool,
    current: bool,
    cx: &App,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<> {
    let theme = cx.theme();
    div()
        .id(id)
        .test_support()
        .flex()
        .flex_none()
        .items_center()
        .w_full()
        .rounded(theme.radius_lg)
        .map(
            |this| {
                if mini {
                    this.flex_col().justify_center().gap(u(6.)).h_16().px(u(2.)).text_size(u(10.))
                } else {
                    this.gap_5().h_12().px_4()
                }
            },
        )
        .hover(|s| s.bg(theme.secondary))
        .when(current, |this| this.bg(theme.secondary).font_weight(FontWeight::MEDIUM))
        .tab_index(0)
        .aria_label(name.clone())
        .border_2()
        .border_color(gpui_kit::transparent_black())
        .focus_visible(|s| s.border_color(theme.ring))
        .children(picture)
        .child(div().max_w_full().truncate().child(name))
}

pub struct Guide {
    sections: Vec<Renderer>,
    request: usize,
}
impl Guide {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let stores = stores(cx).clone();
        cx.observe(&stores.router, |_, _, cx| cx.notify()).detach();
        cx.observe(&stores.player, |_, _, cx| cx.notify()).detach();
        cx.observe(&stores.prefs, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&stores.library, |this, _, event, cx| match event {
            LibraryEvent::Edited | LibraryEvent::PlaylistDeleted => this.load(cx),
        })
        .detach();
        cx.subscribe(&stores.profiles, |this, _, event, cx| match event {
            ProfilesEvent::Switched => {
                this.sections.clear();
                this.load(cx);
            }
            ProfilesEvent::Uncovered if this.sections.is_empty() => this.load(cx),
            ProfilesEvent::Covered | ProfilesEvent::Uncovered => {}
        })
        .detach();
        let mut this = Self { sections: vec![], request: 0 };
        this.load(cx);
        this
    }
    pub fn load(&mut self, cx: &mut Context<Self>) {
        self.request += 1;
        let request = self.request;
        if stores(cx).profiles.read(cx).cover().is_some() {
            return;
        }
        let answer = stores(cx).api.post::<GuideResponse>("guide", json!({}));
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| match answer {
                Ok(guide) if this.request == request => {
                    this.sections = guide.items;
                    cx.notify();
                }
                Ok(_) => {}
                Err(_) if this.request != request => {}
                Err(_) => toast("The sidebar could not be loaded.", cx),
            });
        })
        .detach();
    }

    fn primary(&self, index: usize, entry: &GuideEntryRenderer, mini: bool, cx: &Context<Self>) -> AnyElement {
        let place = entry.navigation_endpoint.as_ref().and_then(Place::of);
        let here = stores(cx).router.read(cx).place();
        // Chips on the home page only change its parameters
        let current = place.as_ref().is_some_and(|place| place == here || place.is_home() && here.is_home());
        let kind = entry.icon.as_ref().map(|icon| icon.icon_type.as_str()).unwrap_or_default();
        let picture = find_icon(&format!("{kind}_ON"), 24.).filter(|_| current).or_else(|| find_icon(kind, 24.));
        let name = entry.formatted_title.plain();
        let open = entry.navigation_endpoint.clone();
        let picture = picture.map(IntoElement::into_any_element);
        entry_row(("entry", index).into(), picture, name, mini, current, cx)
            .role(Role::Link)
            .aria_selected(current)
            .on_click(move |_, window, cx| {
                if let Some(open) = &open {
                    dispatch(open, None, window, cx);
                }
            })
            .into_any_element()
    }
    fn playlist(&self, index: usize, entry: &GuideEntryRenderer, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let place = entry.navigation_endpoint.as_ref().and_then(Place::of);
        let current = place.as_ref() == Some(stores(cx).router.read(cx).place());
        let name = entry.formatted_title.plain();
        let open = entry.navigation_endpoint.clone();
        let play = entry.mouse_over_button.as_ref().and_then(|button| button.play_navigation_endpoint.clone());
        let player = stores(cx).player.read(cx);
        let loaded = play.is_some() && player.matches(play.as_ref());
        let playing = loaded && player.is_playing();
        let button = play.map(|play| {
            let look = Round::of(24., 16.);
            let (kind, look) = if playing {
                ("VOLUME_UP", look)
            } else {
                ("PLAY_ARROW", look.fill(theme.foreground).color(theme.background).hover(theme.foreground.opacity(0.9)))
            };
            let label = format!("{} {name}", if playing { "Pause" } else { "Play" });
            let button = round("play", kind, label, look, cx).on_click(move |_, window, cx| {
                cx.stop_propagation();
                if loaded { send(Command::Toggle, cx) } else { dispatch(&play, None, window, cx) }
            });
            div()
                .absolute()
                .top_4()
                .right_4()
                .child(button)
                .when(!playing, |this| this.opacity(0.).group_hover("playlist", |s| s.opacity(1.)))
        });
        let subtitle = entry.formatted_subtitle.as_ref().map(|text| {
            let marked = has_badges(&entry.subtitle_badges);
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_xs()
                .font_weight(FontWeight::NORMAL)
                .text_color(theme.muted_foreground)
                .when(marked, |this| this.child(badges(&entry.subtitle_badges)))
                .child(div().min_w_0().truncate().child(text.plain()))
        });
        div()
            .id(("playlist", index))
            .test_support()
            .group("playlist")
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .justify_center()
            .gap(u(3.))
            .w_full()
            .h(u(56.))
            .pl_4()
            .pr(u(50.))
            .rounded(theme.radius_lg)
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .hover(|s| s.bg(theme.secondary))
            .when(current, |this| this.bg(theme.secondary))
            .tab_index(0)
            .role(Role::Link)
            .aria_label(name.clone())
            .border_2()
            .border_color(gpui_kit::transparent_black())
            .focus_visible(|s| s.border_color(theme.ring))
            .on_click(move |_, window, cx| {
                if let Some(open) = &open {
                    dispatch(open, None, window, cx);
                }
            })
            .child(div().truncate().child(name.clone()))
            .children(subtitle)
            .children(button)
            .into_any_element()
    }

    fn section(&self, index: usize, section: &GuideSectionRenderer, mini: bool, cx: &Context<Self>) -> Option<AnyElement> {
        let own = section.items.first().is_some_and(|entry| !entry.is_primary) || section.header.is_some();
        if !own {
            let entries = section.items.iter().enumerate().map(|(i, entry)| self.primary(i, entry, mini, cx));
            return Some(div().id(("section", index)).flex_none().children(entries.collect::<Vec<_>>()).into_any_element());
        }
        if mini {
            return None;
        }
        // The playlists scroll on their own, below the button
        let buttons = section.header.iter().flat_map(|header| header.buttons.iter().enumerate());
        let buttons: Vec<_> =
            buttons.filter_map(|(i, data)| button(("button", i), data, cx)).map(|b| div().flex().flex_col().child(b)).collect();
        let entries: Vec<_> = section.items.iter().enumerate().map(|(i, entry)| self.playlist(i, entry, cx)).collect();
        Some(
            div()
                .id(("section", index))
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(div().flex_none().px_3().mb_4().children(buttons))
                .child(div().id("playlists").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().children(entries))
                .into_any_element(),
        )
    }
}

impl Render for Guide {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let Metrics { mini, guide, player_bar, .. } = Metrics::of(window, cx);
        // Artwork runs beneath the rail, except over the player page
        let clear = mini && !stores(cx).router.read(cx).watching();
        let playing = stores(cx).player.read(cx).current().is_some();
        let mut parts = vec![];
        for (index, section) in self.sections.iter().enumerate() {
            let part = match section {
                Renderer::GuideSectionRenderer(section) => self.section(index, section, mini, cx),
                Renderer::GuideSigninPromoRenderer(promo) if !mini => {
                    let text = rich("promo", [&promo.descriptive_text]);
                    let button = promo.sign_in_button.as_ref().and_then(|data| button("sign-in", data, cx));
                    let text = div().mt_2p5().text_xs().line_height(relative(1.5)).text_color(theme.muted_foreground).child(text);
                    Some(div().px_4().children(button.map(|button| div().flex().child(button))).child(text).into_any_element())
                }
                _ => None,
            };
            if let Some(part) = part {
                if !parts.is_empty() {
                    parts.push(div().flex_none().h(px(1.)).my_6().mx_4().bg(theme.border).into_any_element());
                }
                parts.push(part);
            }
        }
        div()
            .id("guide")
            .role(Role::Navigation)
            .aria_label("Main")
            .flex()
            .flex_col()
            .w(u(guide))
            .h_full()
            .pt(u(TOP_BAR + 8.))
            .pb(u(if playing { player_bar } else { 0. }))
            .map(|this| if mini { this.px_1() } else { this.pl_2().pr(u(7.)) })
            .when(!clear, |this| this.bg(theme.sidebar).border_r_1().border_color(theme.sidebar_border))
            .child(div().flex().flex_col().flex_1().min_h_0().overflow_hidden().children(parts))
            // Ours, not a part of the response
            .child(
                entry_row(
                    "settings".into(),
                    find_icon("SETTINGS", 24.).map(IntoElement::into_any_element),
                    "Settings".into(),
                    mini,
                    false,
                    cx,
                )
                .my_2()
                .role(Role::Button)
                .on_click(|_, window, cx| settings::open(window, cx)),
            )
    }
}
