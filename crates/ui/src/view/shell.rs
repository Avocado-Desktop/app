//! The window: which page is shown, and everything around it.
use std::time::Duration;

use avocado_daemon::protocol::Command;
use gpui_kit::{
    Animation, AnimationExt, AnyElement, AnyView, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, Role, SharedString, StatefulInteractiveElement, StyleRefinement, Styled, Window, base::TestSupportExt,
    component::ActiveTheme, div, ease_out_quint, prelude::FluentBuilder, px, relative,
};

use super::{
    guide::Guide,
    page::{Page, Setting, fetch, waiting},
    parts::{Pill, text_pill},
    player_bar::PlayerBar,
    player_page::PlayerPage,
    top_bar::TopBar,
};
use crate::{
    actions::{self, CONTEXT, CloseWindow, Search},
    state::{LibraryEvent, Place, PlayerEvent, Visit, stores, toast},
    theme::{Metrics, TOP_BAR, Typography, u},
};

/// Pages kept for going back to.
const KEPT: usize = 8;

struct Kept {
    visit: Visit,
    place: Place,
    page: Entity<Page>,
}

pub struct Shell {
    /// Has the focus while no control does, so that keys work.
    resting: FocusHandle,
    pages: Vec<Kept>,
    /// Stays until the next one is there.
    shown: Option<Visit>,
    failed: Option<(Visit, SharedString)>,
    loading: bool,
    /// Tells a late answer from the current one.
    request: usize,
    guide: Entity<Guide>,
    top_bar: Entity<TopBar>,
    player_bar: Entity<PlayerBar>,
    player_page: Entity<PlayerPage>,
    title: String,
    /// As last reported.
    fullscreen: Option<bool>,
    lost: bool,
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let resting = cx.focus_handle();
        window.focus(&resting, cx);
        cx.on_focus_lost(window, |this, window, cx| window.focus(&this.resting, cx)).detach();
        let stores = stores(cx).clone();
        cx.observe_in(&stores.router, window, |this, _, _, cx| {
            this.visit(cx);
            cx.notify();
        })
        .detach();
        cx.observe_in(&stores.player, window, |this, _, window, cx| {
            this.report_fullscreen(window, cx);
            cx.notify();
        })
        .detach();
        cx.observe_window_bounds(window, |this, window, cx| this.report_fullscreen(window, cx)).detach();
        cx.observe(&stores.prefs, |_, _, cx| cx.notify()).detach();
        cx.observe(&stores.notices, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&stores.library, |this, _, event, cx| match event {
            LibraryEvent::Edited => this.refresh(cx),
        })
        .detach();
        cx.subscribe_in(&stores.player, window, |this, _, event, window, cx| this.on_player(event, window, cx)).detach();
        let mut this = Self {
            resting,
            pages: vec![],
            shown: None,
            failed: None,
            loading: false,
            request: 0,
            guide: cx.new(Guide::new),
            top_bar: cx.new(|cx| TopBar::new(window, cx)),
            player_bar: cx.new(PlayerBar::new),
            player_page: cx.new(PlayerPage::new),
            title: String::new(),
            fullscreen: None,
            lost: false,
        };
        this.visit(cx);
        this
    }

    /// The desktop's media controls can show and change it.
    fn report_fullscreen(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = window.is_fullscreen();
        if self.fullscreen != Some(now) && stores(cx).player.read(cx).is_connected() {
            self.fullscreen = Some(now);
            actions::send(Command::WindowIsFullscreen(now), cx);
        }
    }
    fn on_player(&mut self, event: &PlayerEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stores = stores(cx).clone();
        match event {
            PlayerEvent::Loaded => stores.router.update(cx, |router, cx| router.watch(cx)),
            PlayerEvent::Toast(text) => toast(text.clone(), cx),
            PlayerEvent::Show => window.activate_window(),
            PlayerEvent::Fullscreen(on) if *on != window.is_fullscreen() => window.toggle_fullscreen(),
            PlayerEvent::Fullscreen(_) => {}
            PlayerEvent::Quit => cx.quit(),
            PlayerEvent::Lost => {
                self.lost = true;
                cx.notify();
            }
        }
    }

    fn page(&self, visit: Visit) -> Option<&Entity<Page>> {
        self.pages.iter().find(|kept| kept.visit == visit).map(|kept| &kept.page)
    }
    /// Shows the place the router is at, fetching it if it isn't there anymore.
    fn visit(&mut self, cx: &mut Context<Self>) {
        let router = stores(cx).router.read(cx);
        let (visit, watching) = (router.visit(), router.watching());
        self.player_page.update(cx, |page, cx| page.set_open(watching, cx));
        if self.page(visit).is_some() {
            self.shown = Some(visit);
            self.failed = None;
            self.loading = false;
            self.request += 1;
        } else if self.request_of(visit) {
            self.load(false, cx);
        }
    }
    /// Whether it has to be asked for: it isn't on its way, and didn't fail already.
    fn request_of(&self, visit: Visit) -> bool {
        self.failed.as_ref().is_none_or(|(failed, _)| *failed != visit) && (!self.loading || self.shown != Some(visit))
    }
    fn load(&mut self, quiet: bool, cx: &mut Context<Self>) {
        self.request += 1;
        self.loading = !quiet;
        if !quiet {
            self.failed = None;
        }
        let router = stores(cx).router.read(cx);
        let (request, visit, place) = (self.request, router.visit(), router.place().clone());
        let answer = fetch(&place, cx);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                if this.request != request {
                    return;
                }
                this.loading = false;
                match answer {
                    Ok(response) => {
                        this.failed = None;
                        this.shown = Some(visit);
                        if let Some(page) = this.page(visit) {
                            page.clone().update(cx, |page, cx| page.replace(response, cx));
                        } else {
                            let setting = Setting::Window { search: place.is_search() };
                            let page = cx.new(|cx| Page::new(setting, response, cx));
                            cx.observe(&page, |this, _, cx| this.update_top_bar(cx)).detach();
                            this.pages.push(Kept { visit, place, page });
                            if this.pages.len() > KEPT {
                                this.pages.remove(0);
                            }
                        }
                    }
                    Err(error) => this.failed = Some((visit, error.to_string().into())),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    /// Something in the library changed: refetch in place, without losing the place in the page.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let router = stores(cx).router.read(cx);
        let visit = router.visit();
        let home = router.place().is_home();
        // Home is long and doesn't depend on ratings; refetching would throw away its loaded shelves
        self.pages.retain(|kept| kept.visit == visit || Some(kept.visit) == self.shown || kept.place.is_home());
        if !home {
            self.load(self.page(visit).is_some(), cx);
        }
    }

    fn update_top_bar(&self, cx: &mut Context<Self>) {
        let scrolled = self.shown.and_then(|visit| self.page(visit)).is_some_and(|page| page.read(cx).is_scrolled());
        let solid = scrolled || stores(cx).router.read(cx).watching();
        let loading = self.loading;
        self.top_bar.update(cx, |bar, cx| bar.set(solid, loading, cx));
    }
    fn update_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (router, player) = (stores(cx).router.read(cx), stores(cx).player.read(cx));
        let name = match player.current().filter(|_| player.is_playing() || router.watching()) {
            Some(item) => {
                let by = item.song.short_byline_text.as_ref().map(|text| text.plain()).unwrap_or_default();
                Some(format!("{} - {by}", item.song.title.plain()))
            }
            None => match router.place() {
                Place::Search { query, .. } => Some(query.clone()),
                Place::Browse { .. } => self.page(router.visit()).and_then(|page| page.read(cx).title().map(SharedString::to_string)),
            },
        };
        let title = name.map_or("Avocado".to_owned(), |name| format!("{name} | Avocado"));
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
    }

    fn content(&self, metrics: &Metrics, cx: &mut Context<Self>) -> AnyElement {
        if let Some((_, reason)) = &self.failed {
            return div()
                .flex()
                .flex_col()
                .items_start()
                .gap_4()
                .pt(u(TOP_BAR + 94.))
                .pl(u(metrics.guide + metrics.gutter))
                .child(div().display(34.).child("That page didn’t load"))
                .child(div().text_color(cx.theme().muted_foreground).child(reason.clone()))
                .child(text_pill("retry", Pill::Filled, "Try again", cx).on_click(cx.listener(|this, _, _, cx| this.load(false, cx))))
                .into_any_element();
        }
        let Some((visit, page)) = self.shown.and_then(|visit| Some((visit, self.page(visit)?))) else {
            return div().pt(u(TOP_BAR)).child(waiting(cx)).into_any_element();
        };
        let mut whole = StyleRefinement::default();
        whole = whole.size_full();
        div()
            .id(("visit", visit as usize))
            .size_full()
            .when(self.loading, |this| this.opacity(0.5))
            .child(AnyView::from(page.clone()).cached(whole))
            .into_any_element()
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        self.update_title(window, cx);
        self.update_top_bar(cx);
        let metrics = Metrics::of(window, cx);
        let shell = div()
            .id("shell")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(theme.background)
            .text_color(theme.foreground)
            .line_height(relative(1.18));
        if self.lost {
            let text = "The background process stopped. Reopen Avocado to continue.";
            let quit = text_pill("quit", Pill::Solid, "Close", cx).on_click(|_, window, _| window.remove_window());
            return shell.flex().flex_col().items_center().justify_center().gap_4().child(text).child(quit);
        }
        let watching = stores(cx).router.read(cx).watching();
        let playing = stores(cx).player.read(cx).current().is_some();
        let bar = if playing { metrics.player_bar } else { 0. };
        let notice = stores(cx).notices.read(cx).current().cloned();
        let sheet = watching.then(|| {
            let motion = Animation::new(Duration::from_millis(300)).with_easing(ease_out_quint());
            let far = metrics.height;
            let sheet = div()
                .absolute()
                .left(u(metrics.guide))
                .w(u(metrics.width - metrics.guide))
                .h(u(metrics.height - TOP_BAR - bar))
                .occlude()
                .child(self.player_page.clone());
            sheet.with_animation("sheet", motion, move |sheet, t| sheet.top(u(TOP_BAR + (1. - t) * far)))
        });
        let shell = shell.key_context(CONTEXT).track_focus(&self.resting);
        let top_bar = self.top_bar.clone();
        actions::handle(shell, &self.resting)
            .on_action(move |_: &Search, window, cx| top_bar.update(cx, |bar, cx| bar.focus(window, cx)))
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_mouse_down(MouseButton::Navigate(gpui_kit::NavigationDirection::Back), |_, _, cx| {
                stores(cx).router.clone().update(cx, |router, cx| router.back(cx));
            })
            .on_mouse_down(MouseButton::Navigate(gpui_kit::NavigationDirection::Forward), |_, _, cx| {
                stores(cx).router.clone().update(cx, |router, cx| router.forward(cx));
            })
            .child(self.content(&metrics, cx))
            .children(sheet)
            .child(div().absolute().top_0().left_0().h_full().child(self.guide.clone()))
            .child(div().absolute().top_0().left_0().w_full().child(self.top_bar.clone()))
            .child(div().absolute().bottom_0().left_0().w_full().child(self.player_bar.clone()))
            .children(notice.map(|text| {
                div()
                    .id("notice")
                    .test_support()
                    .role(Role::Status)
                    .aria_label(text.clone())
                    .absolute()
                    .left_6()
                    .bottom(u(bar + 24.))
                    .max_w(px(480.))
                    .px_6()
                    .py_4()
                    .rounded(theme.radius)
                    .bg(theme.foreground)
                    .text_color(theme.background)
                    .text_sm()
                    .child(text)
            }))
    }
}
