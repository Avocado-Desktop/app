//! Everything on a page that isn't a song, a card or a list: headers, chips, buttons and messages.
use std::rc::Rc;

use avocado_innertube::{
    ButtonRenderer, ChipCloudChipRenderer, Endpoint, MessageRenderer, MusicCardShelfRenderer, MusicDescriptionShelfRenderer,
    MusicImmersiveHeaderRenderer, MusicResponsiveHeaderRenderer, MusicTastebuilderShelfRenderer, MusicVisualHeaderRenderer, Renderer,
    SubscribeButtonRenderer, Text, ToggleButtonRenderer,
};
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window,
    component::{ActiveTheme, button::Button, menu::DropdownMenu},
    div, linear_color_stop, linear_gradient,
    prelude::FluentBuilder,
    px, relative,
};

use super::{
    dialogs::{self, Dialog},
    items::{RowLook, episode, navigation_button, row},
    menu::{MenuOf, menu_button, menu_item},
    parts::{
        Corners, Pill, PlayLook, Round, badges, colored, has_badges, later, picture, pill, play_button, round, round_with, text_pill,
        thumbnail,
    },
    text::{rich, set},
};
use crate::{
    actions::dispatch,
    assets::{find_icon, icon},
    theme::{Metrics, Typography, solid, u},
};

/// Descriptions longer than this start folded.
const LONG: usize = 200;

#[derive(Clone, Copy)]
pub struct Env {
    /// Of the column the node is in.
    pub width: f32,
    pub metrics: Metrics,
    pub chip_height: f32,
}

type Id = (&'static str, usize);

pub fn nodes(name: &'static str, nodes: &[Renderer], env: Env, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
    nodes.iter().enumerate().filter_map(|(i, data)| node((name, i), data, env, window, cx)).collect()
}

/// Nothing for what is known to have no picture; a labelled box for what isn't known, so that gaps are visible.
pub fn node(id: Id, data: &Renderer, env: Env, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let theme = cx.theme().clone();
    Some(match data {
        Renderer::MusicShelfDividerRenderer(_) => return None,
        Renderer::ChipCloudRenderer(cloud) => {
            let chips: Vec<_> =
                cloud.chips.iter().enumerate().map(|(i, data)| chip(("chip", i), data, ChipLook::of(env.chip_height), cx)).collect();
            div().id(id).flex().gap_3().overflow_x_scroll().restrict_scroll_to_axis().children(chips).into_any_element()
        }
        Renderer::ChipCloudChipRenderer(data) => chip(id, data, ChipLook::of(env.chip_height), cx),
        Renderer::MusicSideAlignedItemRenderer(sides) => {
            let start = nodes("start", &sides.start_items, env, window, cx);
            let end = nodes("end", &sides.end_items, env, window, cx);
            let side = || div().flex().items_center().min_w_0();
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .min_h(u(44.))
                .child(side().children(start))
                .child(side().children(end))
                .into_any_element()
        }
        Renderer::MusicSortFilterButtonRenderer(sort) => {
            let title = sort.title.plain();
            let options = sort.menu.options.iter().filter_map(|option| match option {
                Renderer::MusicMultiSelectMenuItemRenderer(option) => {
                    let name = option.title.plain();
                    Some(Choice { selected: name == title, name, endpoint: option.selected_command.clone() })
                }
                _ => None,
            });
            let label = sort.accessibility.as_ref().map_or(title.clone(), |a| a.accessibility_data.label.clone());
            let options = options.collect();
            let button = pill(id, Pill::Filled, cx).border_1().border_color(theme.border).h(u(38.)).rounded(px(20.)).max_w(u(272.));
            choices(button.accessibility_label(label).child(title).child(icon("EXPAND", 18.)), options)
        }
        Renderer::SortFilterSubMenuRenderer(sort) => {
            let options = sort.sub_menu_items.iter().map(|option| Choice {
                name: option.title.clone(),
                selected: option.selected,
                endpoint: option.navigation_endpoint.clone(),
            });
            let label = sort.accessibility.as_ref().map_or("Sort".to_owned(), |a| a.accessibility_data.label.clone());
            let button = pill(id, Pill::Text, cx).px_2().accessibility_label(label);
            choices(button.child(icon("SORT", 24.)).child("Sort"), options.collect())
        }
        Renderer::ButtonRenderer(data) => button(id, data, cx)?,
        Renderer::ToggleButtonRenderer(data) => {
            let data = data.clone();
            later(move |window, cx| toggle_button(id, &data, window, cx))
        }
        Renderer::SubscribeButtonRenderer(data) => subscribe_button(id, data, cx),
        Renderer::MusicPlayButtonRenderer(data) => {
            let look = PlayLook { size: 64., fill: theme.foreground, color: theme.background, overlay: false };
            play_button(id, data, look, cx)
        }
        Renderer::MenuRenderer(menu) => {
            let look = Round::of(40., 22.).fill(theme.secondary).hover(theme.secondary_hover);
            menu_button(id, MenuOf::Own(Rc::new((**menu).clone())), look, cx)?
        }
        Renderer::MusicNavigationButtonRenderer(data) => navigation_button(id, data, env.width, cx),
        Renderer::MessageRenderer(data) => message(id, data, env, window, cx),
        Renderer::MessageSubtextRenderer(data) => {
            div().mt_2().mb_4().text_color(theme.muted_foreground).child(rich(id, [&data.text])).into_any_element()
        }
        Renderer::MusicDescriptionShelfRenderer(data) => description(id, data),
        Renderer::ElementRenderer(data) if data.lyrics().is_some() => {
            let lyrics = data.lyrics()?;
            let footer = lyrics.source_message.as_deref().map(Into::into);
            let shelf = MusicDescriptionShelfRenderer {
                description: lyrics.plain().as_str().into(),
                footer,
                max_collapsed_lines: Some(0),
                ..Default::default()
            };
            description(id, &shelf)
        }
        Renderer::MusicHeaderRenderer(data) => div().display(34.).child(rich(id, [&data.title])).into_any_element(),
        Renderer::GridHeaderRenderer(data) => div().display(34.).child(rich(id, [&data.title])).into_any_element(),
        Renderer::MusicTastebuilderShelfRenderer(data) => tastebuilder(id, data, cx),
        Renderer::MusicCardShelfRenderer(data) => card_shelf(id, data, env, window, cx),
        Renderer::MusicResponsiveHeaderRenderer(data) => responsive_header(id, data, env, window, cx),
        Renderer::MusicVisualHeaderRenderer(data) => channel_header(id, data, env, window, cx),
        Renderer::MusicMultiRowListItemRenderer(data) => episode(id, data, env.width),
        Renderer::MusicImmersiveHeaderRenderer(data) => immersive_header(id, data, env, window, cx),
        other => div()
            .px_3()
            .py_3()
            .border_1()
            .border_dashed()
            .border_color(theme.secondary_hover)
            .rounded(theme.radius_lg)
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(format!("Nothing here draws “{}” yet", other.key()))
            .into_any_element(),
    })
}

struct Choice {
    name: String,
    selected: bool,
    endpoint: Option<Endpoint>,
}
/// A button that opens a list of orderings with a check beside the current one.
fn choices(button: Button, choices: Vec<Choice>) -> AnyElement {
    let choices = Rc::new(choices);
    let menu = button.dropdown_menu(move |mut popup, _, _| {
        popup = popup.min_w(px(242.)).max_w(px(320.));
        for (i, choice) in choices.iter().enumerate() {
            let choices = choices.clone();
            let item = menu_item(choice.name.clone(), choice.selected.then_some("CHECK"));
            popup = popup.item(item.on_click(move |_, window, cx| {
                if let Some(endpoint) = &choices[i].endpoint {
                    dispatch(endpoint, None, window, cx);
                }
            }));
        }
        popup
    });
    menu.into_any_element()
}

#[derive(Clone, Copy)]
pub struct ChipLook {
    pub height: f32,
    pub radius: f32,
    /// Light, to stand out.
    pub solid: bool,
}
impl ChipLook {
    pub fn of(height: f32) -> Self {
        Self { height, radius: 8., solid: false }
    }
}
pub fn chip(id: impl Into<ElementId>, data: &ChipCloudChipRenderer, look: ChipLook, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (fill, color, hover) = if data.is_selected {
        (theme.foreground, theme.background, theme.foreground)
    } else if look.solid {
        (solid(cx), theme.background, theme.foreground.opacity(0.85))
    } else {
        (theme.secondary, theme.foreground, theme.secondary_hover)
    };
    let endpoint = data.on_deselected_command.as_ref().filter(|_| data.is_selected).or(data.navigation_endpoint.as_ref()).cloned();
    let name = data.text.as_ref().map(Text::plain).unwrap_or_default();
    let menu = match &endpoint {
        Some(Endpoint::Menu(items)) => Some(items.iter().filter_map(|item| match item {
            Renderer::MenuNavigationItemRenderer(item) => Some(Choice {
                name: item.text.plain(),
                selected: item.icon.as_ref().is_some_and(|icon| icon.icon_type == "CHECK"),
                endpoint: item.navigation_endpoint.clone(),
            }),
            _ => None,
        })),
        _ => None,
    };
    let menu: Option<Vec<_>> = menu.map(Iterator::collect);
    let glyph = data.icon.as_ref().and_then(|icon| find_icon(&icon.icon_type, 20.));
    // An arrow for the menu comes last
    let (before, after) = if menu.is_some() { (None, glyph) } else { (glyph, None) };
    let button = colored(id, fill, hover, color, cx)
        .rounded(px(look.radius))
        .h(u(look.height))
        .px_3()
        .text_sm()
        .when(look.solid, |this| this.font_weight(FontWeight::MEDIUM))
        .toggled(data.is_selected)
        .accessibility_label(name.clone())
        .children(before)
        .when(!name.is_empty(), |this| this.child(name))
        .children(after);
    if let Some(menu) = menu {
        return choices(button, menu);
    }
    button
        .on_click(move |_, window, cx| {
            if let Some(endpoint) = &endpoint {
                dispatch(endpoint, None, window, cx);
            }
        })
        .into_any_element()
}

/// Nothing for a button that does nothing.
pub fn button(id: impl Into<ElementId>, data: &ButtonRenderer, cx: &App) -> Option<AnyElement> {
    let endpoint = data.action().filter(|_| !data.is_disabled)?.clone();
    let text = data.text.as_ref().map(Text::plain).filter(|text| !text.is_empty());
    let glyph = data.icon.as_ref().and_then(|icon| find_icon(&icon.icon_type, 22.));
    let only_glyph = glyph.is_some() && text.is_none();
    let name = text.or_else(|| Some(data.accessibility_data.as_ref()?.accessibility_data.label.clone())).unwrap_or_default();
    let button = match data.style.as_deref() {
        style if only_glyph || style == Some("STYLE_MONO_ICON") => {
            let theme = cx.theme();
            let look = Round::of(40., 22.).fill(theme.secondary).hover(theme.secondary_hover);
            round_with(id, glyph.unwrap_or_default(), name, look, cx)
        }
        style => {
            let look = match style {
                Some("STYLE_DARK_ON_WHITE" | "STYLE_PRIMARY") => Pill::Solid,
                Some("STYLE_TEXT" | "STYLE_BLUE_TEXT") => Pill::Outline,
                _ => Pill::Filled,
            };
            pill(id, look, cx).accessibility_label(name.clone()).children(glyph).child(name)
        }
    };
    Some(button.on_click(move |_, window, cx| dispatch(&endpoint, None, window, cx)).into_any_element())
}

fn toggle_button(id: Id, data: &ToggleButtonRenderer, window: &mut Window, cx: &mut App) -> AnyElement {
    // Answers at once. A page fetched since then is right again.
    let state = window.use_keyed_state(id, cx, |_, _| (data.is_toggled, data.is_toggled));
    let (sent, now) = *state.read(cx);
    let on = if sent == data.is_toggled { now } else { data.is_toggled };
    let (glyph, text) = if on { (&data.toggled_icon, &data.toggled_text) } else { (&data.default_icon, &data.default_text) };
    let glyph = glyph.as_ref().and_then(|icon| find_icon(&icon.icon_type, 20.));
    let name = text.as_ref().map(Text::plain).unwrap_or_default();
    if glyph.is_none() && name.is_empty() {
        return div().into_any_element();
    }
    let button = if name.is_empty() {
        let theme = cx.theme();
        let look = Round::of(40., 20.).fill(theme.secondary).hover(theme.secondary_hover);
        let label = if on { &data.toggled_tooltip } else { &data.default_tooltip };
        let label = label.clone().unwrap_or_else(|| "Save to library".into());
        round_with(id, glyph.unwrap_or_default(), label.clone(), look, cx).tooltip(label)
    } else {
        pill(id, Pill::Filled, cx).accessibility_label(name.clone()).children(glyph).child(name)
    };
    let default = data.default_service_endpoint.clone();
    let endpoint = if on { data.toggled_service_endpoint.clone() } else { default.clone().or(data.default_navigation_endpoint.clone()) };
    let sent = data.is_toggled;
    let button = button.toggled(on).on_click(move |_, window, cx| {
        if let Some(endpoint) = &endpoint {
            dispatch(endpoint, None, window, cx);
        }
        if default.is_some() {
            set(&state, (sent, !on), cx);
        }
    });
    button.into_any_element()
}

fn subscribe_button(id: Id, data: &SubscribeButtonRenderer, cx: &App) -> AnyElement {
    let service = data.service_endpoints.iter().find(|endpoint| match endpoint {
        Endpoint::Subscribe(_) => !data.subscribed,
        Endpoint::Unsubscribe(_) => data.subscribed,
        Endpoint::Confirm(question) => data.subscribed && matches!(question.action(), Some(Endpoint::Unsubscribe(_))),
        _ => false,
    });
    let endpoint = data.sign_in_endpoint.as_ref().or(service).cloned();
    let plain = |text: &Option<Text>| text.as_ref().map(Text::plain).unwrap_or_default();
    let name = plain(if data.subscribed { &data.subscribed_button_text } else { &data.unsubscribed_button_text });
    let label = format!("{name} {}", plain(&data.subscriber_count_text));
    let theme = cx.theme();
    let button = if data.subscribed { pill(id, Pill::Outline, cx).text_color(theme.muted_foreground) } else { pill(id, Pill::Accent, cx) };
    let button = button.toggled(data.subscribed).accessibility_label(name).child(label.trim().to_owned());
    button
        .on_click(move |_, window, cx| {
            if let Some(endpoint) = &endpoint {
                dispatch(endpoint, None, window, cx);
            }
        })
        .into_any_element()
}

fn message(id: Id, data: &MessageRenderer, env: Env, window: &mut Window, cx: &mut App) -> AnyElement {
    let subtext = data.subtext.as_ref().and_then(|data| node(("subtext", id.1), data, env, window, cx));
    let button = data.button.as_ref().and_then(|data| button("button", data, cx));
    let text = data.text.as_ref().map(|text| rich("text", [text]));
    div()
        .id(id)
        .py_2()
        .children(text.map(|text| div().max_w(u(540.)).line_height(relative(1.5)).child(text)))
        .children(subtext)
        .children(button.map(|button| div().flex().child(button)))
        .into_any_element()
}

/// Lyrics too, which never fold.
fn description(id: Id, data: &MusicDescriptionShelfRenderer) -> AnyElement {
    let data = data.clone();
    later(move |window, cx| build_description(id, &data, window, cx))
}
fn build_description(id: Id, data: &MusicDescriptionShelfRenderer, window: &mut Window, cx: &mut App) -> AnyElement {
    let theme = cx.theme().clone();
    let text = data.description.plain();
    if data.shelf_style.as_deref() == Some("MUSIC_SHELF_STYLE_OPEN_DIALOG_ON_CLICK") {
        let body = data.description.clone();
        return div()
            .id(id)
            .w_full()
            .text_center()
            .text_color(theme.muted_foreground)
            .hover(|s| s.text_color(theme.foreground))
            .line_clamp(2)
            .text_ellipsis()
            .tab_index(0)
            .role(gpui_kit::Role::Button)
            .aria_label("Read the description")
            .on_click(move |_, window, cx| dialogs::open(Dialog::Text { title: "Description".into(), body: body.clone() }, window, cx))
            .child(text)
            .into_any_element();
    }
    let open = window.use_keyed_state(id, cx, |_, _| false);
    let long = data.max_collapsed_lines != Some(0) && text.len() > LONG;
    let folded = long && !*open.read(cx);
    let body = rich("body", [&data.description]);
    let part = |name: &'static str, text: &Option<Text>| text.as_ref().map(|text| rich(name, [text]));
    let header = part("header", &data.header);
    let subheader = part("subheader", &data.subheader);
    let footer = part("footer", &data.footer);
    let muted = || div().text_color(theme.muted_foreground);
    div()
        .children(header.map(|header| div().display(24.).mb_2().child(header)))
        .children(subheader.map(|text| muted().child(text)))
        .child(
            div()
                .mt_2()
                .max_w(u(620.))
                .text_sm()
                .line_height(relative(1.4))
                .whitespace_normal()
                .when(folded, |this| this.line_clamp(3))
                .child(body),
        )
        .when(long, |this| {
            let toggle = text_pill(("toggle", id.1), Pill::Text, if folded { "More" } else { "Less" }, cx).px_0().h_8();
            let toggle = toggle.aria_expanded(!folded).on_click(move |_, _, cx| set(&open, folded, cx));
            this.child(div().flex().mt_1().child(toggle))
        })
        .children(footer.map(|text| muted().mt_4().text_sm().child(text)))
        .into_any_element()
}

fn tastebuilder(id: Id, data: &MusicTastebuilderShelfRenderer, cx: &App) -> AnyElement {
    let theme = cx.theme().clone();
    let secondary = data.secondary_text.as_ref().map(|text| rich("secondary", [text]));
    let button = data.action_button.as_ref().and_then(|data| button("button", data, cx));
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_8()
        .p_6()
        .rounded(theme.radius_lg)
        .bg(theme.secondary)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().display(24.).mb_1().child(rich("primary", [&data.primary_text])))
                .children(secondary.map(|text| div().text_color(theme.muted_foreground).child(text))),
        )
        .children(button)
        .into_any_element()
}

/// The best match of a search.
fn card_shelf(id: Id, data: &MusicCardShelfRenderer, env: Env, window: &mut Window, cx: &mut App) -> AnyElement {
    let theme = cx.theme().clone();
    let beside = !env.metrics.narrow() && !data.contents.is_empty();
    let half = if beside { env.width / 2. } else { env.width };
    let subtitle = data.subtitle.as_ref().map(|text| rich("subtitle", [text]));
    let buttons: Vec<_> = data.buttons.iter().enumerate().filter_map(|(i, data)| button(("button", i), data, cx)).collect();
    let open = data.on_tap.clone();
    let art = data.thumbnail.as_deref().map(|art| {
        div()
            .id("art")
            .size(u(100.))
            .flex_none()
            .on_click(move |_, window, cx| {
                if let Some(open) = &open {
                    dispatch(open, None, window, cx);
                }
            })
            .child(thumbnail(art, 8., cx))
    });
    let main = div()
        .flex()
        .items_center()
        .gap_4()
        .w(u(half))
        .min_w_0()
        .px_4()
        .py(u(if env.metrics.narrow() { 20. } else { 32. }))
        .children(art)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().display(24.).mb_2().line_clamp(2).text_ellipsis().child(rich("title", [&data.title])))
                .children(subtitle.map(|text| div().text_color(theme.muted_foreground).line_clamp(2).text_ellipsis().child(text)))
                .child(div().flex().flex_wrap().gap_2().mt_3().children(buttons)),
        );
    let menu = data.menu.as_ref().and_then(|menu| menu_button("menu", MenuOf::Own(Rc::new((**menu).clone())), Round::of(40., 22.), cx));
    let main = main.children(menu);
    let songs: Vec<_> = data
        .contents
        .iter()
        .enumerate()
        .filter_map(|(i, data)| match data {
            Renderer::MusicResponsiveListItemRenderer(song) => {
                let look = RowLook { width: half - 16., height: 64., stacked: false };
                Some(row(("song", i), &Rc::new((**song).clone()), look))
            }
            other => node(("song", i), other, env, window, cx),
        })
        .collect();
    let shade =
        linear_gradient(180., linear_color_stop(theme.foreground.opacity(0.15), 0.), linear_color_stop(theme.foreground.opacity(0.09), 1.));
    div()
        .id(id)
        .flex()
        .when(!beside, |this| this.flex_col())
        .rounded(theme.radius_lg)
        .overflow_hidden()
        .bg(shade)
        .child(main)
        .when(!songs.is_empty(), |this| this.child(div().w(u(half)).min_w_0().p_2().bg(theme.background.opacity(0.35)).children(songs)))
        .into_any_element()
}

/// Of a playlist or album: the left column of a page in two columns.
fn responsive_header(id: Id, data: &MusicResponsiveHeaderRenderer, env: Env, window: &mut Window, cx: &mut App) -> AnyElement {
    let theme = cx.theme().clone();
    let art = (env.width - 16.).min(245.);
    let owner = data.facepile.as_ref().map(|pile| &pile.avatar_stack_view_model);
    let owner = owner.and_then(|owner| Some((owner.text.as_ref()?.content.clone(), owner.avatars.first())));
    let muted = || div().text_color(theme.muted_foreground);
    let by = data.strapline_text_one.as_ref().map(|text| rich("by", [text]));
    let by_art = data.strapline_thumbnail.as_deref().map(|art| {
        let url = art.thumbnail.at_least(48.);
        div().size(u(24.)).flex_none().child(picture(url, Corners::Circle, false, cx))
    });
    let title = rich("title", [&data.title]);
    // How long an episode is comes as a line of its own, which starts with its separator
    let length = data.progress.as_ref().and_then(|progress| progress.playback_progress_text.as_ref());
    let subtitle = joined(data.subtitle.as_ref(), length).map(|text| rich("subtitle", [&text]));
    let marked = has_badges(&data.subtitle_badge).then(|| badges(&data.subtitle_badge));
    let second = data.second_subtitle.as_ref().map(|text| rich("second", [text]));
    let about = data.description.as_ref().map(|about| description(("about", 0), about));
    // Next to many others, the play button is one of them, or the row would be too wide
    let many = data.buttons.len() > 3;
    let buttons = data.buttons.iter().enumerate().filter_map(|(i, data)| match data {
        Renderer::MusicPlayButtonRenderer(play) if many => {
            let look = PlayLook { size: 40., fill: theme.secondary, color: theme.foreground, overlay: false };
            Some(play_button(("button", i), play, look, cx))
        }
        data => node(("button", i), data, env, window, cx),
    });
    let buttons: Vec<_> = buttons.collect();
    div()
        .id(id)
        .flex()
        .flex_col()
        .items_center()
        .text_center()
        .children(by.map(|by| div().flex().items_center().justify_center().gap_2().max_w_full().mb_4().children(by_art).child(by)))
        .children(data.thumbnail.as_deref().map(|data| div().size(u(art)).child(thumbnail(data, 12., cx))))
        .child(div().display(28.).mt_4().mb_2().child(title))
        .children(owner.map(|(name, photo)| {
            let photo = photo.and_then(|photo| photo.avatar_view_model.image.sources.last());
            let photo = photo.map(|photo| div().size(u(24.)).child(picture(Some(&photo.url), Corners::Circle, false, cx)));
            div().flex().items_center().gap_2().mt_1().mb_3().text_xs().children(photo).child(name)
        }))
        .children(subtitle.map(|text| muted().flex().items_center().justify_center().gap_1().children(marked).child(text)))
        .children(second.map(|text| muted().child(text)))
        .children(about.map(|about| div().w_full().mt_2().child(about)))
        .child(div().flex().items_center().map(|row| if many { row.gap_4() } else { row.gap_8() }).mt_4().children(buttons))
        .into_any_element()
}

/// One line out of two parts, the second of which brings its separator.
pub fn joined(first: Option<&Text>, second: Option<&Text>) -> Option<Text> {
    let runs: Vec<_> = [first, second].into_iter().flatten().flat_map(|text| text.runs.iter().cloned()).collect();
    (!runs.is_empty()).then_some(Text { runs })
}

/// Of a channel with nothing but a small picture.
fn channel_header(id: Id, data: &MusicVisualHeaderRenderer, env: Env, window: &mut Window, cx: &mut App) -> AnyElement {
    let art = data.foreground_thumbnail.as_deref().map(|art| div().size(u(96.)).flex_none().child(thumbnail(art, 48., cx)));
    let subscribe = data.subscription_button.as_ref().and_then(|data| node(("subscribe", 0), data, env, window, cx));
    let others = data.menu.as_ref().map(|menu| nodes("button", &menu.top_level_buttons, env, window, cx)).unwrap_or_default();
    let menu = data.menu.as_ref().and_then(|menu| menu_button("menu", MenuOf::Own(Rc::new((**menu).clone())), Round::of(40., 22.), cx));
    let buttons = div().flex().flex_wrap().items_center().gap_2().mt_3().children(subscribe).children(others).children(menu);
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_6()
        .children(art)
        .child(div().flex_1().min_w_0().child(div().display(34.).truncate().child(rich("title", [&data.title]))).child(buttons))
        .into_any_element()
}

/// Of an artist: a wide picture that the page fades into. Takes the width of the window.
fn immersive_header(id: Id, data: &MusicImmersiveHeaderRenderer, env: Env, window: &mut Window, cx: &mut App) -> AnyElement {
    let theme = cx.theme().clone();
    let Metrics { width, height, guide, gutter, mini, .. } = env.metrics;
    let tall = (height * 0.78).min(566.);
    // The narrow guide lies over the picture
    let left = if mini { 0. } else { guide };
    let art = data.thumbnail.as_deref().map(|data| {
        let list = &data.thumbnail;
        let url = list.at_least(1200.);
        // Shows the upper part of what doesn't fit, where faces are
        let ratio = list.thumbnails.iter().find(|t| Some(t.url.as_str()) == url).and_then(|t| Some(t.height? / t.width?)).unwrap_or(1.);
        let whole = ((width - left) * ratio as f32).max(tall);
        let placed = div().absolute().left(u(left)).right_0().h(u(whole)).top(u((tall - whole) * 0.2)).opacity(0.75);
        placed.child(picture(url, Corners::Radius(0.), false, cx))
    });
    let page = theme.background;
    let fade = linear_gradient(180., linear_color_stop(page.opacity(0.), 0.), linear_color_stop(page, 1.));
    let audience = data.monthly_listener_count.as_ref().map(|text| rich("audience", [text]));
    let about = data.description.as_ref().filter(|text| !text.is_empty());
    let more = about.map(|body| {
        let (title, body) = (data.title.plain(), body.clone());
        let more = text_pill("more", Pill::Text, "More", cx).px_0().h_8();
        more.on_click(move |_, window, cx| dialogs::open(Dialog::Text { title: title.clone(), body: body.clone() }, window, cx))
    });
    let about = about.map(|text| rich("about", [text]));
    let named = |name: &'static str, data: &Option<Renderer>, window: &mut Window, cx: &mut App| match data {
        // Here the play button is a pill or a round one next to others, not the large one of a playlist
        Some(Renderer::MusicPlayButtonRenderer(play)) => {
            let look = PlayLook { size: 48., fill: solid(cx), color: cx.theme().background, overlay: false };
            Some(play_button(name, play, look, cx))
        }
        Some(data) => node((name, 0), data, env, window, cx),
        None => None,
    };
    let play = named("play", &data.play_button, window, cx);
    let radio = named("radio", &data.start_radio_button, window, cx);
    let subscribe = named("subscribe", &data.subscription_button, window, cx);
    let menu = data.menu.as_ref().and_then(|menu| menu_button("menu", MenuOf::Own(Rc::new((**menu).clone())), Round::of(40., 22.), cx));
    let share = data.share_endpoint.clone().map(|share| {
        let button = round("share", "SHARE", "Share", Round::of(40., 22.), cx).tooltip("Share");
        button.on_click(move |_, window, cx| dispatch(&share, None, window, cx))
    });
    div()
        .id(id)
        .relative()
        .w_full()
        .h(u(tall))
        .overflow_hidden()
        .children(art)
        .child(div().absolute().left_0().w_full().bottom_0().h(relative(0.6)).bg(fade))
        .child(
            div()
                .absolute()
                .bottom_0()
                .left(u(guide + gutter))
                .right(u(gutter))
                .flex()
                .flex_col()
                .items_start()
                .child(div().display(28.).child(rich("title", [&data.title])))
                .children(audience.map(|text| div().mt_1().text_sm().text_color(theme.muted_foreground).child(text)))
                .children(
                    about.map(|text| div().mt_6().max_w(u(640.)).text_sm().line_height(u(20.)).line_clamp(2).text_ellipsis().child(text)),
                )
                .children(more)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .mt_6()
                        .children(play)
                        .children(radio)
                        .children(subscribe)
                        .children(share)
                        .children(menu),
                ),
        )
        .into_any_element()
}

/// A button under a list that opens the rest.
pub fn more_pill(id: impl Into<ElementId>, text: &Text, endpoint: &Endpoint, cx: &App) -> AnyElement {
    let endpoint = endpoint.clone();
    let button = text_pill(id, Pill::Filled, text.plain(), cx);
    div().flex().child(button.on_click(move |_, window, cx| dispatch(&endpoint, None, window, cx))).into_any_element()
}
