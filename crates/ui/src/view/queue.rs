//! Up next.
use std::{rc::Rc, time::Duration};

use avocado_daemon::protocol::{Command, ItemId};
use avocado_innertube::Text;
use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, DragMoveEvent, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    ListAlignment, ListOffset, ListState, ParentElement, Pixels, Render, Role, SharedString, StatefulInteractiveElement, Styled, Task,
    Window,
    base::TestSupportExt,
    component::{ActiveTheme, scroll::ScrollableElement, switch::Switch},
    div, list,
    prelude::FluentBuilder,
    px,
};

use super::{
    menu::{MenuOf, menu_button_watched, with_context_menu},
    nodes::{ChipLook, chip},
    parts::{Corners, Round, badges, has_badges, picture, round, tabular},
    text::set,
};
use crate::{
    actions::send,
    state::{Item, stores},
    theme::{scrim, u},
};

const ROW: f32 = 57.;
/// How close to an edge a dragged song makes the queue scroll.
const EDGE: Pixels = px(48.);

/// A song on its way to another place.
struct Dragged(ItemId);
/// The song under the pointer meanwhile.
struct Ghost(SharedString);
impl Render for Ghost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let look = div().px_4().py_2().max_w(u(320.)).truncate().rounded(theme.radius).bg(theme.popover).text_color(theme.foreground);
        look.shadow_md().child(self.0.clone())
    }
}

pub struct Queue {
    list: ListState,
    /// The rows that `list` knows of.
    rows: Vec<ItemId>,
    shown: Option<ItemId>,
    dragged: Option<ItemId>,
    /// Where it would land, counted in rows from the top.
    gap: Option<usize>,
    /// Pixels per step, while it is near an edge.
    drift: f32,
    drifting: Option<Task<()>>,
}

impl Queue {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let stores = stores(cx).clone();
        cx.observe(&stores.player, |this, _, cx| this.follow(cx)).detach();
        cx.observe(&stores.library, |_, _, cx| cx.notify()).detach();
        // Around the rows: the header, and the end
        let list = ListState::new(2, ListAlignment::Top, px(400.));
        let mut this = Self { list, rows: vec![], shown: None, dragged: None, gap: None, drift: 0., drifting: None };
        this.follow(cx);
        this
    }
    fn follow(&mut self, cx: &mut Context<Self>) {
        let player = stores(cx).player.clone();
        let player = player.read(cx);
        let rows: Vec<_> = player.queue().iter().map(|item| item.id).collect();
        if rows != self.rows {
            let start = rows.iter().zip(&self.rows).take_while(|(a, b)| a == b).count();
            let rest = (rows.len() - start).min(self.rows.len() - start);
            let end = rows.iter().rev().zip(self.rows.iter().rev()).take(rest).take_while(|(a, b)| a == b).count();
            self.list.splice(1 + start..1 + self.rows.len() - end, rows.len() - start - end);
            self.rows = rows;
        }
        let current = player.current().map(|item| item.id);
        if current != self.shown {
            self.shown = current;
            self.center();
        }
        cx.notify();
    }
    /// Brings the current song into view.
    pub fn center(&self) {
        let Some(at) = self.rows.iter().position(|id| Some(*id) == self.shown) else { return };
        // Not measured before it is shown for the first time
        let height = self.list.viewport_bounds().size.height.as_f32().max(400.);
        let above = (height / 2. / ROW) as usize;
        self.list.scroll_to(ListOffset { item_ix: (at + 1).saturating_sub(above), offset_in_item: px(0.) });
        if self.list.viewport_bounds().size.height > px(0.) {
            self.list.scroll_to_reveal_item(at + 1);
        }
    }

    fn on_drag_move(&mut self, event: &DragMoveEvent<Dragged>, cx: &mut Context<Self>) {
        let (pointer, view) = (event.event.position, self.list.viewport_bounds());
        self.dragged = Some(event.drag(cx).0);
        let gap = view.contains(&pointer).then(|| {
            // The first row whose middle is below the pointer
            let rows = self.rows.len();
            let below = (0..rows).find(|i| self.list.bounds_for_item(i + 1).is_some_and(|row| pointer.y < row.center().y));
            let last = (0..rows).rev().find(|i| self.list.bounds_for_item(i + 1).is_some());
            below.or(last.map(|i| i + 1)).unwrap_or(0)
        });
        self.drift = if gap.is_none() {
            0.
        } else if pointer.y < view.top() + EDGE {
            -8.
        } else if pointer.y > view.bottom() - EDGE {
            8.
        } else {
            0.
        };
        if self.drift != 0. && self.drifting.is_none() {
            self.drifting = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_millis(16)).await;
                    let goes_on = this.update(cx, |this, cx| {
                        let goes_on = this.drift != 0. && cx.has_active_drag();
                        if goes_on {
                            this.list.scroll_by(px(this.drift));
                            cx.notify();
                        } else {
                            this.drifting = None;
                        }
                        goes_on
                    });
                    if !matches!(goes_on, Ok(true)) {
                        return;
                    }
                }
            }));
        }
        if gap != self.gap {
            self.gap = gap;
            cx.notify();
        }
    }
    fn on_drop(&mut self, dragged: &Dragged, cx: &mut Context<Self>) {
        let from = self.rows.iter().position(|id| *id == dragged.0);
        if let (Some(from), Some(gap)) = (from, self.gap) {
            self.move_to(dragged.0, if gap > from { gap - 1 } else { gap }, cx);
        }
        (self.dragged, self.gap, self.drift) = (None, None, 0.);
        cx.notify();
    }
    fn move_to(&self, item: ItemId, to: usize, cx: &App) {
        let from = self.rows.iter().position(|id| *id == item);
        if from != Some(to) && to < self.rows.len() {
            send(Command::Move { item, to }, cx);
        }
    }

    fn line(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if index == 0 {
            return self.header(cx);
        }
        let player = stores(cx).player.clone();
        let Some(item) = player.read(cx).queue().get(index - 1).cloned() else {
            if player.read(cx).has_more() {
                send(Command::LoadMore, cx);
            }
            return div().h_6().into_any_element();
        };
        self.row(index - 1, item, window, cx)
    }
    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let player = stores(cx).player.read(cx);
        let header = player.header();
        let named = |text: Option<&Text>, otherwise: &str| {
            text.map(Text::plain).filter(|text| !text.is_empty()).unwrap_or_else(|| otherwise.to_owned())
        };
        let from = named(header.map(|header| &header.title), "Playing from");
        let name = named(header.and_then(|header| header.subtitle.as_ref()), "Queue");
        let look = ChipLook { height: 32., radius: 16., solid: true };
        let save =
            header.into_iter().flat_map(|header| header.buttons.iter().enumerate()).map(|(i, data)| chip(("save", i), data, look, cx));
        let save: Vec<_> = save.collect();
        let chips = player.chips().map(|cloud| {
            let chips = cloud.chips.iter().enumerate().map(|(i, data)| chip(("chip", i), data, ChipLook::of(32.), cx));
            div().id("chips").flex().gap_3().mb(u(18.)).overflow_x_scroll().restrict_scroll_to_axis().children(chips.collect::<Vec<_>>())
        });
        let autoplay = player.has_automix().then(|| {
            let hint = div().mt(u(6.)).text_xs().font_weight(FontWeight::NORMAL).text_color(theme.muted_foreground);
            let text = div().flex_1().min_w_0().child("Autoplay").child(hint.child("Add similar content to the end of the queue"));
            let switch = Switch::new("autoplay").checked(player.status().autoplay).accessibility_label("Autoplay");
            let switch = switch.on_click(|on, _, cx| send(Command::SetAutoplay(*on), cx));
            div().flex().items_center().gap_3().px_2().mb_4().text_sm().font_weight(FontWeight::MEDIUM).child(text).child(switch)
        });
        let text = div()
            .flex_1()
            .min_w_0()
            .child(div().mb_1().text_xs().text_color(theme.muted_foreground).child(from))
            .child(div().truncate().text_sm().font_weight(FontWeight::MEDIUM).child(name));
        div()
            .pt_4()
            .child(div().flex().items_center().gap_3().h(u(38.)).mb_4().child(text).children(save))
            .children(chips)
            .children(autoplay)
            .into_any_element()
    }
    fn row(&self, index: usize, item: Rc<Item>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let id = item.id;
        let menu_open = window.use_keyed_state(("menu-of", id as usize), cx, |_, _| false);
        let player = stores(cx).player.read(cx);
        let current = self.shown == Some(id);
        let pausing = current && player.is_playing();
        let title: SharedString = item.song.title.plain().into();
        let activate = move |cx: &mut App| send(if current { Command::Toggle } else { Command::Jump(id) }, cx);

        let play = round(
            "play",
            if pausing { "PAUSE" } else { "PLAY_ARROW" },
            format!("{} {title}", if pausing { "Pause" } else { "Play" }),
            Round::of(32., 24.).fill(scrim()).hover(scrim()),
            cx,
        );
        let play = play.rounded(px(0.)).on_click(move |_, _, cx| {
            cx.stop_propagation();
            activate(cx);
        });
        let art = div().relative().flex_none().size_8().overflow_hidden().rounded(u(2.));
        let art = art.child(picture(item.song.thumbnail.at_least(60.), Corners::Radius(2.), true, cx));
        let play = div().absolute().inset_0().child(play);
        let art = art.child(play.when(!current, |this| this.opacity(0.).group_hover("song", |s| s.opacity(1.))));
        let byline = item.song.short_byline_text.as_ref().map(Text::plain);
        let text = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(div().truncate().font_weight(FontWeight::MEDIUM).child(title.clone()))
            .children(byline.map(|text| {
                let marks = has_badges(&item.song.badges).then(|| badges(&item.song.badges));
                let line = div().flex().items_center().gap_1().text_color(theme.muted_foreground).children(marks);
                line.child(div().min_w_0().truncate().child(text))
            }));

        let menu = MenuOf::Song(item.clone());
        let held = *menu_open.read(cx);
        let button = menu_button_watched("menu", menu.clone(), Round::of(36., 22.), move |open, _, cx| set(&menu_open, *open, cx), cx);
        let length = item.song.length_text.as_ref().map(Text::plain).unwrap_or_default();
        let length = tabular(div().text_color(theme.muted_foreground).child(length));
        let end = div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_end()
            .min_w(u(44.))
            .h_full()
            .child(if held { length.opacity(0.) } else { length.group_hover("song", |s| s.opacity(0.)) })
            .child(div().absolute().right_0().children(button).when(!held, |this| this.opacity(0.).group_hover("song", |s| s.opacity(1.))));

        let line = || div().absolute().left_0().right_0().h(px(2.)).bg(theme.drop_target);
        let last = index + 1 == self.rows.len();
        let ghost = title.clone();
        let row = div()
            .id(("song", id as usize))
            .test_support()
            .group("song")
            .relative()
            .flex()
            .items_center()
            .gap_4()
            .w_full()
            .h(u(ROW))
            .px_2()
            .border_b_1()
            .border_color(theme.border)
            .when(current, |this| this.bg(theme.secondary))
            .when(!current, |this| this.hover(|s| s.bg(theme.list_hover)))
            .when(self.dragged == Some(id), |this| this.opacity(0.4))
            .tab_index(0)
            .role(Role::ListItem)
            .aria_label(title)
            .aria_selected(current)
            .focus_visible(|s| s.bg(theme.list_active))
            .on_click(move |event, _, cx| {
                if matches!(event, ClickEvent::Keyboard(_)) || event.click_count() == 2 {
                    activate(cx);
                }
            })
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let to = match event.keystroke.key.as_str() {
                    "up" if event.keystroke.modifiers.alt => index.checked_sub(1),
                    "down" if event.keystroke.modifiers.alt => Some(index + 1),
                    _ => return,
                };
                cx.stop_propagation();
                if let Some(to) = to {
                    this.move_to(id, to, cx);
                }
            }))
            .on_drag(Dragged(id), move |_, _, _, cx| cx.new(|_| Ghost(ghost.clone())))
            .child(art)
            .child(text)
            .child(end)
            .when(self.gap == Some(index), |this| this.child(line().top(px(-1.))))
            .when(last && self.gap == Some(index + 1), |this| this.child(line().bottom(px(-1.))));
        with_context_menu(row, menu)
    }
}

impl Render for Queue {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.dragged.is_some() && !cx.has_active_drag() {
            // Let go somewhere else
            (self.dragged, self.gap) = (None, None);
        }
        div()
            .id("queue")
            .relative()
            .size_full()
            .on_drag_move(cx.listener(|this, event, _, cx| this.on_drag_move(event, cx)))
            .on_drop(cx.listener(|this, dragged, _, cx| this.on_drop(dragged, cx)))
            .child(list(self.list.clone(), cx.processor(Self::line)).size_full())
            .vertical_scrollbar(&self.list)
    }
}
