//! The logo, search and settings. Also what the window is moved by.
use std::time::Duration;

use avocado_daemon::protocol::{Command, Source};
use avocado_innertube::{Endpoint, Renderer, SearchSuggestionRenderer, SuggestionsResponse};
use gpui_kit::{
    Anchor, Animation, AnimationExt, AnyElement, AppContext, Context, Entity, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled, Task, Window,
    base::TestSupportExt,
    component::{
        ActiveTheme, TitleBar,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu, PopupMenuItem},
    },
    deferred, div, img,
    prelude::FluentBuilder,
    px, relative,
};
use serde_json::json;

use super::{
    dialogs::{self, Dialog},
    items::{RowLook, row},
    menu::menu_item,
    parts::{Round, disabled, round},
    text::rich,
};
use crate::{
    actions::{dispatch, go, send},
    assets::icon,
    state::{Place, stores},
    theme::{DISPLAY, Metrics, RAIL, TOP_BAR, u},
};

const DEBOUNCE: Duration = Duration::from_millis(150);
/// Back and forward.
const HISTORY: f32 = 88.;
/// Where the logo ends beside the menu button.
const LOGO_END: f32 = 188.;
/// What the title bar keeps free on its left.
const INSET: f32 = 12.;

pub struct TopBar {
    input: Entity<InputState>,
    suggestions: Vec<Vec<Renderer>>,
    open: bool,
    /// Replaced by the next one, which cancels it.
    asking: Option<Task<()>>,
    /// The page has been scrolled away from its top, or something lies over it.
    solid: bool,
    loading: bool,
}
impl TopBar {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search songs, albums, artists"));
        cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Change => this.suggest(cx),
            InputEvent::PressEnter { .. } => {
                this.submit(cx);
                // Keys work again on the results
                window.blur(cx);
            }
            InputEvent::Focus => {
                this.open = true;
                cx.notify();
            }
            InputEvent::Blur => {}
        })
        .detach();
        let stores = stores(cx).clone();
        cx.observe_in(&stores.router, window, |this, router, window, cx| {
            this.close(cx);
            if let Place::Search { query, .. } = router.read(cx).place().clone()
                && this.input.read(cx).value() != query
            {
                this.input.update(cx, |input, cx| input.set_value(query, window, cx));
                // Setting it isn't typing
                this.asking = None;
            }
        })
        .detach();
        cx.observe(&stores.player, |_, _, cx| cx.notify()).detach();
        cx.observe(&stores.prefs, |_, _, cx| cx.notify()).detach();
        Self { input, suggestions: vec![], open: false, asking: None, solid: false, loading: false }
    }
    pub fn set(&mut self, solid: bool, loading: bool, cx: &mut Context<Self>) {
        if (self.solid, self.loading) != (solid, loading) {
            (self.solid, self.loading) = (solid, loading);
            cx.notify();
        }
    }
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }
    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.asking = None;
        cx.notify();
    }

    fn suggest(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let typed = self.input.read(cx).value();
        if typed.trim().is_empty() {
            self.suggestions.clear();
            self.asking = None;
            return;
        }
        self.asking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let api = cx.update(|cx| stores(cx).api.clone());
            // Optional: submitting still works, and reports errors
            let Ok(answer) = api.post::<SuggestionsResponse>("music/get_search_suggestions", json!({ "input": typed })).await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.suggestions = answer.contents.into_iter().map(|section| section.0.contents).filter(|list| !list.is_empty()).collect();
                this.open = true;
                cx.notify();
            });
        }));
    }
    fn submit(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value().trim().to_owned();
        self.close(cx);
        if !query.is_empty() {
            go(Place::Search { query, params: None }, cx);
        }
    }

    fn results(&self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let sections = self.suggestions.iter().enumerate().map(|(at, section)| {
            let rows = section.iter().enumerate().filter_map(|(i, node)| match node {
                Renderer::SearchSuggestionRenderer(data) => Some(self.suggestion(i, data, cx)),
                Renderer::MusicResponsiveListItemRenderer(data) => {
                    let look = RowLook { width: width - 16., height: 64., stacked: true };
                    Some(div().mx_2().child(row(("item", i), &std::rc::Rc::new((**data).clone()), look)).into_any_element())
                }
                _ => None,
            });
            let rows: Vec<_> = rows.collect();
            div().id(("section", at)).when(at > 0, |this| this.mt_2().pt_2().border_t_1().border_color(theme.border)).children(rows)
        });
        let sections: Vec<_> = sections.collect();
        div()
            .id("suggestions")
            .absolute()
            .top(relative(1.))
            .left_0()
            .w_full()
            .max_h(window.viewport_size().height - px(160.))
            .overflow_y_scroll()
            .py_2()
            .bg(theme.status_bar)
            .border_1()
            .border_t_0()
            .border_color(theme.input)
            .rounded_b(theme.radius_lg)
            .occlude()
            .children(sections)
            .into_any_element()
    }
    fn suggestion(&self, index: usize, data: &SearchSuggestionRenderer, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let name = data.suggestion.plain();
        let open: Option<Endpoint> = data.navigation_endpoint.clone();
        div()
            .id(("suggestion", index))
            .test_support()
            .flex()
            .items_center()
            .gap_4()
            .h_10()
            .px_4()
            .tab_index(0)
            .role(Role::ListBoxOption)
            .aria_label(name)
            .hover(|s| s.bg(theme.secondary))
            .focus_visible(|s| s.bg(theme.secondary))
            .on_click(move |_, window, cx| {
                if let Some(open) = &open {
                    dispatch(open, None, window, cx);
                }
            })
            .child(icon("SEARCH", 20.).text_color(theme.foreground.opacity(0.5)))
            .child(div().min_w_0().truncate().child(rich("text", [&data.suggestion])))
            .into_any_element()
    }

    fn field(&self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let focused = self.input.focus_handle(cx).is_focused(window);
        let suggesting = self.open && !self.suggestions.is_empty();
        let quiet = theme.foreground.opacity(0.5);
        let clear = (!self.input.read(cx).value().is_empty()).then(|| {
            round("clear", "CLOSE", "Clear search", Round::of(28., 18.), cx).on_click(cx.listener(|this, _, window, cx| {
                this.suggestions.clear();
                this.input.update(cx, |input, cx| {
                    input.set_value("", window, cx);
                    input.focus(window, cx);
                });
            }))
        });
        let field = div()
            .flex()
            .items_center()
            .gap(u(6.))
            .w_full()
            .h(u(42.))
            .pl_4()
            .pr_2()
            .rounded(theme.radius_lg)
            .when(suggesting, |this| this.rounded_b_none())
            .bg(if focused { theme.status_bar } else { theme.foreground.opacity(0.15) })
            .border_1()
            .border_color(theme.input)
            .child(icon("SEARCH", 20.).text_color(quiet))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.input).text_size(u(16.)).appearance(false).bordered(false).aria_label("Search")),
            )
            .children(clear);
        let results = suggesting.then(|| deferred(self.results(width, window, cx)).with_priority(1));
        div()
            .id("search")
            .role(Role::Search)
            .relative()
            .w_full()
            // The bar behind it moves the window
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if this.open {
                    this.close(cx);
                }
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key != "escape" {
                    return;
                }
                cx.stop_propagation();
                if this.open && !this.suggestions.is_empty() {
                    this.close(cx);
                    this.focus(window, cx);
                } else {
                    window.blur(cx);
                }
            }))
            .child(field)
            .children(results)
            .into_any_element()
    }

    fn settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let player = stores(cx).player.read(cx);
        let (source, locked) = (player.source(), player.is_source_locked());
        round("settings", "MORE_VERT", "Settings", Round::default(), cx)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                let muted = cx.theme().muted_foreground;
                let option = |value: Source, name: &'static str, hint: &'static str| {
                    let on = source == Some(value);
                    let item = PopupMenuItem::element(move |_, _| {
                        let text = div().flex_1().child(name).child(div().mt_1().text_xs().text_color(muted).child(hint));
                        let mark = div().size_5().when(on, |this| this.child(icon("CHECK", 20.)));
                        div().flex().items_center().gap_4().w_full().py_2().px_2().child(icon("SOURCE", 20.)).child(text).child(mark)
                    });
                    item.accessibility_label(name).disabled(locked && !on).on_click(move |_, _, cx| {
                        if !on {
                            send(Command::SetSource(value), cx);
                        }
                    })
                };
                let mut menu = menu.min_w(px(300.)).label("Where responses come from");
                menu = menu.item(option(Source::Catalog, "Catalog", "Built from the local library")).item(option(
                    Source::Live,
                    "Live",
                    "The real YouTube Music API, signed out",
                ));
                if source == Some(Source::Fixtures) {
                    menu = menu.item(option(Source::Fixtures, "Fixtures", "Recorded YouTube Music responses"));
                }
                if locked {
                    menu = menu.label("Set by AVOCADO_SOURCE");
                }
                let shortcuts = menu_item("Keyboard shortcuts", Some("KEYBOARD"));
                menu.separator().item(shortcuts.on_click(|_, window, cx| dialogs::open(Dialog::Shortcuts, window, cx)))
            })
            .into_any_element()
    }
}

impl Render for TopBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let metrics = Metrics::of(window, cx);
        let Metrics { width, mini, guide, gutter, .. } = metrics;
        let router = stores(cx).router.read(cx);
        let (search, back, forward) = (router.place().is_search(), router.can_go_back(), router.can_go_forward());
        let loading = self.loading || stores(cx).player.read(cx).status().loading;

        let left = if mini { LOGO_END } else { guide };
        // As far left as it can go beside the arrows; over the results on a search page; else where pages start
        let controls = 160.;
        let start = if search {
            guide + metrics.search_gutter()
        } else if mini && width < 1150. {
            (width - 480.) / 2.
        } else if mini {
            RAIL + gutter
        } else {
            guide + gutter
        };
        let start = start.max(left + HISTORY);
        let field_width = (width - start - controls).min(480.);

        let logo = div()
            .id("logo")
            .flex()
            .items_center()
            .gap(u(6.))
            .tab_index(0)
            .role(Role::Link)
            .aria_label("Avocado home")
            .rounded(theme.radius)
            .focus_visible(|s| s.bg(theme.secondary))
            .on_click(|_, _, cx| go(Place::home(), cx))
            .child(img("avocado/icon.svg").size_6())
            .child(div().font_family(DISPLAY).font_weight(FontWeight::EXTRA_BOLD).text_size(u(18.)).child("Avocado"));
        let toggle = round("guide", "MENU", "Toggle guide", Round::default(), cx)
            .on_click(|_, _, cx| stores(cx).prefs.clone().update(cx, |prefs, cx| prefs.toggle_guide(cx)));
        let step = Round::of(36., 24.);
        let step_back = disabled(round("back", "CHEVRON_LEFT", "Back", step, cx).tooltip("Back"), !back)
            .on_click(|_, _, cx| stores(cx).router.clone().update(cx, |router, cx| router.back(cx)));
        let step_forward = disabled(round("forward", "CHEVRON_RIGHT", "Forward", step, cx).tooltip("Forward"), !forward)
            .on_click(|_, _, cx| stores(cx).router.clone().update(cx, |router, cx| router.forward(cx)));
        let clear = gpui_kit::transparent_black();
        let progress = loading.then(|| {
            let motion = Animation::new(Duration::from_secs(1)).repeat().with_max_fps(60.);
            let bar = div().absolute().h_full().w(relative(0.3)).bg(theme.primary);
            let bar = bar.with_animation("progress", motion, |bar, t| bar.left(relative(-0.3 + 1.3 * t)));
            div()
                .id("loading")
                .aria_label(SharedString::from("Loading"))
                .absolute()
                .left_0()
                .bottom_0()
                .w_full()
                .h(px(2.))
                .overflow_hidden()
                .child(bar)
        });
        div()
            .relative()
            .w_full()
            .h(u(TOP_BAR))
            .child(
                TitleBar::new()
                    .h(u(TOP_BAR))
                    .bg(if self.solid { theme.title_bar } else { clear })
                    .border_color(if self.solid { theme.title_bar_border } else { clear })
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .items_center()
                            .justify_end()
                            .h_full()
                            .pr_2()
                            .child(div().absolute().left(u(16. - INSET)).flex().items_center().gap_3().child(toggle).child(logo))
                            .child(
                                div().absolute().left(u(start - INSET - HISTORY + 4.)).flex().gap_1().child(step_back).child(step_forward),
                            )
                            .child(div().absolute().left(u(start - INSET)).w(u(field_width)).child(self.field(field_width, window, cx)))
                            .child(self.settings(cx)),
                    ),
            )
            .children(progress)
    }
}
