use std::rc::Rc;

use avocado_daemon::protocol::ItemId;
use avocado_innertube::{
    Endpoint, LikeButtonRenderer, LikeStatus, MenuRenderer, MusicResponsiveListItemRenderer, MusicTwoRowItemRenderer, Renderer, Text,
};
use gpui_kit::{
    Anchor, AnyElement, App, ElementId, IntoElement, ParentElement, SharedString, Styled, Window,
    component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
    div, px,
};

use super::parts::{Round, round};
use crate::{
    actions::dispatch,
    assets::find_icon,
    state::{Item, press, stores},
    theme::u,
};

/// Whose menu it is. Keeps its owner's data alive instead of copying the menu for every frame.
#[derive(Clone)]
pub enum MenuOf {
    Row(Rc<MusicResponsiveListItemRenderer>),
    Card(Rc<MusicTwoRowItemRenderer>),
    Song(Rc<Item>),
    Own(Rc<MenuRenderer>),
}
impl MenuOf {
    pub fn menu(&self) -> Option<&MenuRenderer> {
        match self {
            Self::Row(row) => row.menu.as_deref(),
            Self::Card(card) => card.menu.as_deref(),
            Self::Song(item) => item.song.menu.as_deref(),
            Self::Own(menu) => Some(menu),
        }
    }
    /// The queue row it belongs to.
    fn item(&self) -> Option<ItemId> {
        match self {
            Self::Song(item) => Some(item.id),
            _ => None,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.menu().is_none_or(|menu| menu.items.is_empty())
    }
}

struct Entry {
    label: SharedString,
    icon: Option<String>,
    endpoint: Option<Endpoint>,
}
/// The kinds of menu item, in one shape.
fn entry_of(node: &Renderer, cx: &App) -> Option<Entry> {
    let entry = |text: &Text, icon: &Option<avocado_innertube::Icon>, endpoint: &Option<Endpoint>| Entry {
        label: text.plain().into(),
        icon: icon.as_ref().map(|icon| icon.icon_type.clone()),
        endpoint: endpoint.clone(),
    };
    match node {
        // Searches within a podcast, which there is nothing for here
        Renderer::MenuServiceItemRenderer(item) if matches!(&item.service_endpoint, Some(Endpoint::Unknown(name)) if name == "playlistFilterSearchEndpoint") => {
            None
        }
        Renderer::MenuNavigationItemRenderer(item) => Some(entry(&item.text, &item.icon, &item.navigation_endpoint)),
        Renderer::MenuServiceItemRenderer(item) => Some(entry(&item.text, &item.icon, &item.service_endpoint)),
        Renderer::MenuServiceItemDownloadRenderer(_) => {
            let endpoint = Some(Endpoint::Unknown("download".into()));
            Some(Entry { label: "Download".into(), icon: Some("OFFLINE_DOWNLOAD".into()), endpoint })
        }
        Renderer::ToggleMenuServiceItemRenderer(item) => {
            let rated = match &item.default_service_endpoint {
                Some(Endpoint::Like(like)) => stores(cx).library.read(cx).rating(like.target.video_id.as_deref()),
                _ => None,
            };
            let starts_liked = item.default_icon.as_ref().is_some_and(|icon| icon.icon_type == "UNFAVORITE");
            let token = |endpoint: &Option<Endpoint>| match endpoint {
                Some(Endpoint::Feedback(feedback)) => Some(feedback.feedback_token.clone()),
                _ => None,
            };
            let pressed = token(&item.default_service_endpoint)
                .and_then(|first| stores(cx).library.read(cx).is_pressed(&first, token(&item.toggled_service_endpoint).as_deref()));
            let rated = rated.map(|status| (status == LikeStatus::Like) != starts_liked);
            let toggled = rated.or(pressed).unwrap_or(item.is_toggled);
            Some(match &item.toggled_text {
                Some(text) if toggled => entry(text, &item.toggled_icon, &item.toggled_service_endpoint),
                _ => entry(&item.default_text, &item.default_icon, &item.default_service_endpoint),
            })
        }
        _ => None,
    }
}

/// One row of any menu.
pub fn menu_item(label: impl Into<SharedString>, icon: Option<&str>) -> PopupMenuItem {
    let icon = icon.map(str::to_owned);
    item_with(label, move |_| icon.as_deref().and_then(|icon| find_icon(icon, 20.)).map(IntoElement::into_any_element))
}
/// The same with another picture, 20 pixels wide.
pub fn item_with(label: impl Into<SharedString>, picture: impl Fn(&App) -> Option<AnyElement> + 'static) -> PopupMenuItem {
    let label = label.into();
    let name = label.clone();
    PopupMenuItem::element(move |window, cx| {
        let height = if window.viewport_size().height < px(700.) { 36. } else { 44. };
        div()
            .flex()
            .items_center()
            .gap_4()
            .h(u(height))
            .px_2()
            .child(div().size_5().flex_none().children(picture(cx)))
            .child(div().min_w_0().truncate().child(label.clone()))
    })
    .accessibility_label(name)
}
fn fill(mut popup: PopupMenu, of: &MenuOf, cx: &App) -> PopupMenu {
    popup = popup.min_w(px(242.)).max_w(px(320.));
    let item = of.item();
    for Entry { label, icon, endpoint } in of.menu().into_iter().flat_map(|menu| &menu.items).filter_map(|node| entry_of(node, cx)) {
        popup = popup.item(menu_item(label, icon.as_deref()).on_click(move |_, window, cx| {
            if let Some(endpoint) = &endpoint {
                dispatch(endpoint, item, window, cx);
            }
        }));
    }
    popup
}

/// The ⋮ button. Draws nothing for an empty menu.
pub fn menu_button(id: impl Into<ElementId>, of: MenuOf, look: Round, cx: &App) -> Option<AnyElement> {
    menu_button_watched(id, of, look, |_, _, _| {}, cx)
}
pub fn menu_button_watched(
    id: impl Into<ElementId>,
    of: MenuOf,
    look: Round,
    on_open_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Option<AnyElement> {
    if of.is_empty() {
        return None;
    }
    let button = round(id, "MORE_VERT", "Action menu", look, cx);
    let menu = button.dropdown_menu_with_anchor(Anchor::TopRight, move |popup, _, cx| fill(popup, &of, cx));
    Some(menu.on_open_change(on_open_change).into_any_element())
}
/// Opens the same menu with a right click, or the menu key while `element` has the focus.
pub fn with_context_menu<E: ContextMenuExt + IntoElement + 'static>(element: E, of: MenuOf) -> AnyElement {
    if of.is_empty() {
        return element.into_any_element();
    }
    element.context_menu(move |popup, _, cx| fill(popup, &of, cx)).into_any_element()
}

/// Dislike and like, in this order.
pub fn thumbs(button: &LikeButtonRenderer, look: Round, reversed: bool, cx: &App) -> Vec<AnyElement> {
    let now = stores(cx).library.read(cx).status(button);
    let thumb = |wanted: LikeStatus| {
        let on = now == wanted;
        let (id, kind, label) = match wanted {
            LikeStatus::Dislike => ("dislike", if on { "DISLIKE_ON" } else { "DISLIKE" }, "Dislike"),
            _ => ("like", if on { "LIKE_ON" } else { "LIKE" }, "Like"),
        };
        let button = button.clone();
        round(id, kind, label, look, cx)
            .tooltip(label)
            .toggled(on)
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                press(&button, wanted, window, cx);
            })
            .into_any_element()
    };
    let mut thumbs = vec![thumb(LikeStatus::Dislike), thumb(LikeStatus::Like)];
    if reversed {
        thumbs.reverse();
    }
    thumbs
}
