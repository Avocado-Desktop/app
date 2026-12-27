//! Songs, albums and the like, as rows and as cards.
use std::rc::Rc;

use avocado_innertube::{
    LikeStatus, MusicItemThumbnailOverlayRenderer, MusicMultiRowListItemRenderer, MusicNavigationButtonRenderer,
    MusicResponsiveListItemRenderer, MusicTwoRowItemRenderer,
};
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, Role, SharedString, StatefulInteractiveElement,
    Styled, Window, base::TestSupportExt, component::ActiveTheme, div, linear_color_stop, linear_gradient, prelude::FluentBuilder, px,
    relative, rgb,
};

use super::{
    menu::{MenuOf, menu_button, menu_button_watched, thumbs, with_context_menu},
    nodes::joined,
    parts::{Corners, PlayLook, Round, badges, has_badges, is_circle, is_current, later, picture, play_button, tabular, thumbnail, veil},
    text::{rich, set},
};
use crate::{
    actions::dispatch,
    assets::{find_icon, icon},
    state::{like_button_of, stores},
    theme::{scrim, u},
};

/// Whether a row or card shows its buttons.
#[derive(Clone, Copy, Default, PartialEq)]
struct Attention {
    hovered: bool,
    menu_open: bool,
}

fn overlay(data: &MusicItemThumbnailOverlayRenderer, size: f32, group: SharedString, focused: bool, cx: &App) -> AnyElement {
    let Some(play) = data.content.as_deref() else { return div().into_any_element() };
    let corner = data.content_position.as_deref().is_some_and(|position| position.ends_with("BOTTOM_RIGHT"));
    let layer = div().absolute().inset_0().flex();
    let layer = if corner {
        let shade = linear_gradient(180., linear_color_stop(scrim().opacity(0.8), 0.), linear_color_stop(scrim().opacity(0.), 0.4));
        layer.bg(shade).items_end().justify_end().p_3().child(play_button("play", play, PlayLook::overlay(40., scrim(), cx), cx))
    } else {
        let look = PlayLook::overlay(size, gpui_kit::transparent_black(), cx);
        layer.bg(veil()).items_center().justify_center().child(play_button("play", play, look, cx))
    };
    // Stays while this is what's playing
    let shown = focused || is_current(play, cx);
    layer.when(!shown, |this| this.opacity(0.).group_hover(group, |s| s.opacity(1.))).into_any_element()
}

/// An album, artist, playlist or video: a picture over two lines.
pub fn card(id: impl Into<ElementId>, data: &Rc<MusicTwoRowItemRenderer>, width: f32) -> AnyElement {
    let (id, data) = (id.into(), data.clone());
    later(move |window, cx| build_card(id, &data, width, window, cx))
}
fn build_card(id: ElementId, data: &Rc<MusicTwoRowItemRenderer>, width: f32, window: &mut Window, cx: &mut App) -> AnyElement {
    let state = window.use_keyed_state(id.clone(), cx, |_, cx| (cx.focus_handle(), Attention::default()));
    let (focus, attention) = state.read(cx).clone();
    let focused = focus.contains_focused(window, cx) && window.last_input_was_keyboard();
    let theme = cx.theme().clone();
    let art = data.thumbnail_renderer.as_deref();
    let circle = is_circle(art);
    let wide = data.aspect_ratio.as_deref().is_some_and(|ratio| ratio.contains("16_9"));
    let height = if wide { width * 9. / 16. } else { width };
    let group: SharedString = "card".into();
    let menu = MenuOf::Card(data.clone());
    let label = [data.title.plain(), data.subtitle.as_ref().map(|t| t.plain()).unwrap_or_default()].join(", ");
    let open = data.navigation_endpoint.clone();

    let picture = div()
        .id("art")
        .relative()
        .w_full()
        .h(u(height))
        .mb_4()
        .overflow_hidden()
        .map(|this| if circle { this.rounded_full() } else { this.rounded(theme.radius_lg) })
        .children(art.map(|art| thumbnail(art, 8., cx)))
        .children(data.thumbnail_overlay.as_deref().map(|data| overlay(data, height, group.clone(), focused, cx)));
    let look = Round::of(36., 22.).hover(scrim());
    let on_menu = {
        let state = state.clone();
        move |open: &bool, _: &mut Window, cx: &mut App| {
            let (focus, attention) = state.read(cx).clone();
            set(&state, (focus, Attention { menu_open: *open, ..attention }), cx);
        }
    };
    let button = menu_button_watched("menu", menu.clone(), look, on_menu, cx).map(|button| {
        let shown = focused || attention.menu_open;
        div().absolute().top_1().right_1().child(button).when(!shown, |this| this.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.)))
    });
    let subtitle = data.subtitle.as_ref().map(|text| rich("subtitle", [text]));
    let marked = has_badges(&data.subtitle_badges);
    let text = div()
        .flex()
        .flex_col()
        .when(circle, |this| this.items_center().text_center())
        .child(div().max_w_full().font_weight(FontWeight::MEDIUM).line_clamp(2).text_ellipsis().child(rich("title", [&data.title])))
        .child(
            div()
                .flex()
                .gap_1()
                .mt(u(3.))
                .max_w_full()
                .text_color(theme.muted_foreground)
                .when(marked, |this| this.child(badges(&data.subtitle_badges)))
                .child(div().min_w_0().line_clamp(2).text_ellipsis().children(subtitle)),
        );
    let card = div()
        .id(id)
        .test_support()
        .group(group)
        .relative()
        // The focus ring lies outside of the card
        .w(u(width + 4.))
        .m(px(-2.))
        .border_2()
        .border_color(gpui_kit::transparent_black())
        .flex_none()
        .track_focus(&focus)
        .tab_index(0)
        .role(Role::Link)
        .aria_label(label)
        .rounded(theme.radius)
        .focus_visible(|s| s.border_color(theme.ring))
        .on_click(move |_, window, cx| {
            if let Some(open) = &open {
                dispatch(open, None, window, cx);
            }
        })
        .child(picture)
        .children(button)
        .child(text);
    with_context_menu(card, menu)
}

#[derive(Clone, Copy)]
pub struct RowLook {
    pub width: f32,
    pub height: f32,
    /// Lines under each other even where the response asks for columns.
    pub stacked: bool,
}

/// A song or anything else in a list. The response picks between a table row and two stacked lines; narrow ones are always stacked.
pub fn row(id: impl Into<ElementId>, data: &Rc<MusicResponsiveListItemRenderer>, look: RowLook) -> AnyElement {
    let (id, data) = (id.into(), data.clone());
    later(move |window, cx| build_row(id, &data, look, window, cx))
}
fn build_row(id: ElementId, data: &Rc<MusicResponsiveListItemRenderer>, look: RowLook, window: &mut Window, cx: &mut App) -> AnyElement {
    let state = window.use_keyed_state(id.clone(), cx, |_, cx| (cx.focus_handle(), Attention::default()));
    let (focus, attention) = state.read(cx).clone();
    let focused = focus.contains_focused(window, cx) && window.last_input_was_keyboard();
    let active = attention.hovered || attention.menu_open || focused;
    let theme = cx.theme().clone();
    let group: SharedString = "row".into();
    let menu = MenuOf::Row(data.clone());

    let texts: Vec<_> = data.flex_columns.iter().filter_map(|column| column.text.as_ref()).filter(|text| !text.is_empty()).collect();
    let (title, others) = texts.split_first().map_or((None, &[][..]), |(title, others)| (Some(*title), others));
    let video_id = data.playlist_item_data.as_ref().map(|item| item.video_id.as_str()).filter(|id| !id.is_empty());
    let rating = video_id.and_then(|id| like_button_of(data.menu.as_deref(), Some(id)));
    let liked = rating.as_ref().is_some_and(|button| stores(cx).library.read(cx).status(button) == LikeStatus::Like);

    // Album tracks: a number where others have a picture
    let numbered = data.index.is_some() && data.thumbnail.is_none();
    let tall = data.item_height.as_deref().is_some_and(|height| height.ends_with("TALL"));
    let table = !look.stacked && !numbered && data.flex_column_display_style.is_none() && look.width >= 640.;
    let compact = look.width <= 480.;
    let height = if table {
        49.
    } else if tall {
        80.
    } else if numbered {
        76.
    } else {
        look.height
    };
    let lead = if table {
        32.
    } else if tall {
        56.
    } else {
        48.
    };
    let marked = has_badges(&data.badges);
    let muted = theme.muted_foreground;

    let picture = (data.thumbnail.is_some() || data.index.is_some()).then(|| {
        div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(u(lead))
            .overflow_hidden()
            .map(|this| if is_circle(data.thumbnail.as_deref()) { this.rounded_full() } else { this.rounded(u(2.)) })
            .when(table, |this| this.mr_2())
            .children(data.thumbnail.as_deref().map(|art| thumbnail(art, 2., cx)))
            .when(numbered, |this| {
                let number = data.index.as_ref().map(|t| t.plain()).unwrap_or_default();
                this.child(div().font_weight(FontWeight::MEDIUM).text_color(muted).child(number))
            })
            .children(data.overlay.as_deref().map(|data| overlay(data, lead, group.clone(), focused, cx)))
    });
    let place = data.custom_index_column.as_deref().map(|place| {
        let color = match place.icon_color_style.as_deref() {
            Some(style) if style.ends_with("GREEN") => theme.success,
            Some(style) if style.ends_with("RED") => theme.danger,
            _ => muted,
        };
        let moved = place.icon.as_ref().and_then(|icon| find_icon(&icon.icon_type, 12.)).map(|icon| icon.text_color(color));
        let number = tabular(div().min_w(u(20.)).text_center().font_weight(FontWeight::MEDIUM).child(place.text.plain()));
        div().flex().flex_none().items_center().gap_1().child(number).children(moved)
    });
    let open = data.navigation_endpoint.clone();
    // A title without a link of its own opens the whole row
    let title = title.map(|text| {
        let mut text = text.clone();
        if let (Some(open), Some(run)) = (&open, text.runs.first_mut())
            && run.navigation_endpoint.is_none()
        {
            run.navigation_endpoint = Some(open.clone());
        }
        rich("title", [&text])
    });
    let title = div().font_weight(FontWeight::MEDIUM).truncate().children(title);
    let columns = if table {
        let first = div().flex_basis(relative(0.)).min_w_0().flex_grow(2.1).child(title);
        let rest: Vec<_> = others
            .iter()
            .enumerate()
            .map(|(i, text)| {
                let line = div().flex().items_center().gap_1().text_color(muted).flex_basis(relative(0.)).min_w_0().flex_grow(1.);
                line.when(marked && i == 0, |this| this.child(badges(&data.badges)))
                    .child(div().min_w_0().truncate().child(rich(("column", i), [*text])))
            })
            .collect();
        div().flex().items_center().gap_4().child(first).children(rest)
    } else {
        let second = (!others.is_empty()).then(|| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_color(muted)
                .when(!tall, |this| this.text_sm())
                .when(marked, |this| this.child(badges(&data.badges)))
                .child(div().min_w_0().truncate().child(rich("second", others.iter().copied())))
        });
        div().flex().flex_col().gap_1().child(title).children(second)
    };

    let size = Round::of(if compact { 36. } else { 40. }, 20.);
    let on_menu = {
        let state = state.clone();
        move |open: &bool, _: &mut Window, cx: &mut App| {
            let (focus, attention) = state.read(cx).clone();
            set(&state, (focus, Attention { menu_open: *open, ..attention }), cx);
        }
    };
    let buttons = active.then(|| {
        let thumbs = rating.as_ref().map(|button| thumbs(button, size, false, cx)).unwrap_or_default();
        let more = menu_button_watched("menu", menu.clone(), Round { glyph: 22., ..size }, on_menu, cx);
        div().flex().items_center().children(thumbs).children(more)
    });
    let fixed: Vec<_> = data
        .fixed_columns
        .iter()
        .filter_map(|column| column.text.as_ref())
        .filter(|_| !compact)
        .map(|text| tabular(div().min_w(u(44.)).text_right().text_color(muted).child(text.plain())))
        .collect();
    let end = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_end()
        .gap_2()
        .when(table, |this| this.w(u(172.)))
        .when(liked && !active, |this| this.child(div().px(u(10.)).child(icon("LIKE_ON", 18.))))
        .children(buttons)
        .children(fixed);

    let label = texts.iter().map(|text| text.plain()).collect::<Vec<_>>().join(", ");
    let row = div()
        .id(id)
        .test_support()
        .group(group)
        .relative()
        .flex()
        .items_center()
        .gap_4()
        .w_full()
        .h(u(height))
        .px_2()
        .rounded(theme.radius)
        .when(table, |this| this.border_b_1().border_color(theme.border).rounded_none())
        .track_focus(&focus)
        .tab_index(0)
        .role(Role::ListItem)
        .aria_label(label)
        .focus_visible(|s| s.bg(theme.list_active))
        .on_hover(move |hovered, _, cx| {
            let (focus, attention) = state.read(cx).clone();
            set(&state, (focus, Attention { hovered: *hovered, ..attention }), cx);
        })
        .when_some(open, |this, open| this.on_click(move |_, window, cx| dispatch(&open, None, window, cx)))
        .children(place)
        .children(picture)
        .child(columns.flex_1().min_w_0())
        .child(end);
    with_context_menu(row, menu)
}

/// An episode of a podcast: a wide picture next to what it is about.
pub fn episode(id: impl Into<ElementId>, data: &MusicMultiRowListItemRenderer, width: f32) -> AnyElement {
    let (id, data) = (id.into(), data.clone());
    later(move |window, cx| build_episode(id, &data, width, window, cx))
}
fn build_episode(id: ElementId, data: &MusicMultiRowListItemRenderer, width: f32, window: &mut Window, cx: &mut App) -> AnyElement {
    let theme = cx.theme().clone();
    let focus = window.use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle()).read(cx).clone();
    let focused = focus.contains_focused(window, cx) && window.last_input_was_keyboard();
    let group: SharedString = "row".into();
    let menu = data.menu.as_ref().map(|menu| MenuOf::Own(Rc::new((**menu).clone())));
    let progress = data.playback_progress.as_deref();
    let heard = progress.map_or(0., |progress| progress.playback_progress_percentage as f32 / 100.).clamp(0., 1.);
    let line = joined(data.subtitle.as_ref(), progress.and_then(|progress| progress.playback_progress_text.as_ref()));
    let wide = if width < 480. { 112. } else { 160. };
    let art = data.thumbnail.as_deref().map(|art| {
        div()
            .relative()
            .flex_none()
            .w(u(wide))
            .h(u(wide * 9. / 16.))
            .overflow_hidden()
            .rounded(theme.radius)
            // The pictures are wide, and would only be made smaller for their sides
            .child(picture(art.thumbnail.at_least(320.), Corners::Radius(4.), false, cx))
            .children(data.overlay.as_deref().map(|data| overlay(data, 48., group.clone(), focused, cx)))
            .when(heard > 0., |this| {
                let bar = div().absolute().left_0().bottom_0().h(u(4.));
                this.child(bar.w_full().bg(theme.secondary_hover))
                    .child(div().absolute().left_0().bottom_0().h(u(4.)).w(relative(heard)).bg(theme.primary))
            })
    });
    let muted = || div().text_sm().text_color(theme.muted_foreground);
    let about = data.description.as_ref().filter(|text| !text.is_empty());
    let text = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(div().font_weight(FontWeight::MEDIUM).line_clamp(2).text_ellipsis().child(rich("title", [&data.title])))
        .children(line.map(|line| muted().truncate().child(rich("line", [&line]))))
        .children(about.map(|about| muted().line_clamp(2).text_ellipsis().child(about.plain())));
    let button = menu.clone().and_then(|menu| menu_button("menu", menu, Round::of(40., 22.), cx));
    let open = data.on_tap.clone();
    let row = div()
        .id(id)
        .test_support()
        .group(group)
        .flex()
        .items_center()
        .gap_4()
        .w_full()
        .py_3()
        .px_2()
        .border_b_1()
        .border_color(theme.border)
        .track_focus(&focus)
        .tab_index(0)
        .role(Role::ListItem)
        .aria_label(data.title.plain())
        .focus_visible(|s| s.bg(theme.list_active))
        .when_some(open, |this, open| this.on_click(move |_, window, cx| dispatch(&open, None, window, cx)))
        .children(art)
        .child(text)
        .children(button);
    match menu {
        Some(menu) => with_context_menu(row, menu),
        None => row.into_any_element(),
    }
}

/// A genre, mood or shortcut, with a stripe in its own colour.
pub fn navigation_button(id: impl Into<ElementId>, data: &MusicNavigationButtonRenderer, width: f32, cx: &App) -> AnyElement {
    let theme = cx.theme().clone();
    let picture = data.icon_style.as_ref().and_then(|style| find_icon(&style.icon.icon_type, 24.));
    let open = data.click_command.clone();
    let name = data.button_text.plain();
    div()
        .id(id)
        .test_support()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .w(u(width))
        .h_12()
        .px_4()
        .rounded(u(6.))
        .overflow_hidden()
        .bg(theme.secondary)
        .hover(|s| s.bg(theme.secondary_hover))
        .font_weight(FontWeight::MEDIUM)
        .when_some(data.solid.as_ref(), |this, solid| {
            this.border_l(gpui_kit::px(6.)).border_color(rgb(solid.left_stripe_color & 0x00ff_ffff))
        })
        .tab_index(0)
        .role(Role::Link)
        .aria_label(name.clone())
        .focus_visible(|s| s.bg(theme.secondary_hover))
        .on_click(move |_, window, cx| {
            if let Some(open) = &open {
                dispatch(open, None, window, cx);
            }
        })
        .children(picture)
        .child(div().min_w_0().truncate().child(name))
        .into_any_element()
}
