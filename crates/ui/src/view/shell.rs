//! The window: which page is shown, and everything around it.
use std::time::Duration;

use avocado_daemon::protocol::{Command, Part};
use avocado_innertube::PageResponse;
use gpui_kit::{
    Animation, AnimationExt, AnyElement, AnyView, App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Render, Role, SharedString, StatefulInteractiveElement, StyleRefinement, Styled, Task, Window,
    WindowBounds,
    base::TestSupportExt,
    component::{ActiveTheme, WindowExt},
    div, ease_out_quint,
    prelude::FluentBuilder,
    px, relative,
};

use serde_json::json;

use super::{
    guide::Guide,
    lock::LockScreen,
    page::{Page, Setting, waiting},
    parts::{Pill, text_pill},
    player_bar::PlayerBar,
    player_page::PlayerPage,
    top_bar::TopBar,
};
use crate::{
    actions::{self, CONTEXT, CloseWindow, Search},
    state::{
        LibraryEvent, PagePosition, Place, PlayerEvent, Position, ProfilesEvent, ReloadSections, Restored, TaskFinished, Visit, WindowSize,
        place_of, stores, toast,
    },
    theme::{Metrics, TOP_BAR, Typography, u},
};

/// Pages kept for going back to.
const KEPT: usize = 8;
/// How long the window has to keep its size before that is saved.
const RESIZED: Duration = Duration::from_millis(300);

struct Kept {
    visit: Visit,
    page: Entity<Page>,
}

pub struct Shell {
    /// Has the focus while no control does, so that keys work.
    resting: FocusHandle,
    pages: Vec<Kept>,
    /// Those of the last window that weren't shown again yet.
    earlier: Vec<PagePosition>,
    /// The player page was open from the start, so it doesn't come in.
    settled: bool,
    /// Replaced by the next one, which cancels it.
    resizing: Option<Task<()>>,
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
    lock: Entity<LockScreen>,
    title: String,
    /// As last reported.
    fullscreen: Option<bool>,
    lost: bool,
}

impl Shell {
    pub fn new(restored: Restored, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let resting = cx.focus_handle();
        window.focus(&resting, cx);
        cx.on_focus_lost(window, |this, window, cx| window.focus(&this.resting, cx)).detach();
        let stores = stores(cx).clone();
        cx.observe_in(&stores.router, window, |this, _, _, cx| {
            this.settled = false;
            this.visit(cx);
            this.remember(cx);
            cx.notify();
        })
        .detach();
        cx.observe_in(&stores.player, window, |this, _, window, cx| {
            this.report_fullscreen(window, cx);
            cx.notify();
        })
        .detach();
        cx.observe_window_bounds(window, |this, window, cx| {
            this.report_fullscreen(window, cx);
            this.keep_size(window, cx);
        })
        .detach();
        cx.observe(&stores.prefs, |_, _, cx| cx.notify()).detach();
        cx.observe(&stores.notices, |_, _, cx| cx.notify()).detach();
        cx.observe(&stores.library, |this, _, cx| this.remember(cx)).detach();
        cx.subscribe(&stores.router, |this, _, ReloadSections(token), cx| this.reload_sections(token.clone(), cx)).detach();
        cx.subscribe(&stores.library, |this, _, event, cx| match event {
            LibraryEvent::Edited => this.refresh(false, cx),
            LibraryEvent::PlaylistDeleted => this.refresh(true, cx),
        })
        .detach();
        cx.subscribe_in(&stores.player, window, |this, _, event, window, cx| this.on_player(event, window, cx)).detach();
        // Songs may have got their names
        cx.subscribe(&stores.tasks, |this, _, _: &TaskFinished, cx| this.refresh(false, cx)).detach();
        cx.observe(&stores.profiles, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&stores.profiles, window, |this, _, event, window, cx| this.on_profiles(event, window, cx)).detach();
        let Restored { position, page, .. } = restored;
        let (earlier, search, tab) = match position {
            Some(position) => (position.pages, position.search, Some(position.tab)),
            None => Default::default(),
        };
        let top_bar = cx.new(|cx| TopBar::new(search, window, cx));
        let player_page = cx.new(|cx| PlayerPage::new(tab, cx));
        cx.observe(&top_bar, |this, _, cx| this.remember(cx)).detach();
        cx.observe(&player_page, |this, _, cx| this.remember(cx)).detach();
        let mut this = Self {
            resting,
            pages: vec![],
            earlier,
            settled: true,
            resizing: None,
            shown: None,
            failed: None,
            loading: false,
            request: 0,
            guide: cx.new(Guide::new),
            top_bar,
            player_bar: cx.new(PlayerBar::new),
            player_page,
            lock: cx.new(|cx| LockScreen::new(window, cx)),
            title: String::new(),
            fullscreen: None,
            lost: false,
        };
        if let Some(page) = page {
            let router = stores.router.read(cx);
            this.show(router.visit(), router.place().is_search(), page, cx);
        }
        this.visit(cx);
        if is_covered(cx) {
            this.lock.update(cx, |lock, cx| lock.prepare(window, cx));
        }
        this
    }

    /// For the next window.
    fn remember(&self, cx: &App) {
        let shown = self.pages.iter().map(|kept| kept.page.read(cx).position(kept.visit));
        let position = Position {
            router: stores(cx).router.read(cx).clone(),
            pages: self.earlier.iter().cloned().chain(shown).collect(),
            search: self.top_bar.read(cx).text(cx).into(),
            tab: self.player_page.read(cx).selected().to_string(),
            ratings: stores(cx).library.read(cx).ratings().clone(),
        };
        stores(cx).api.remember(position);
    }
    fn keep_size(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (bounds, maximized) = match window.window_bounds() {
            WindowBounds::Windowed(bounds) => (bounds, false),
            WindowBounds::Maximized(bounds) => (bounds, true),
            // Passes
            WindowBounds::Fullscreen(_) => return,
        };
        let size = Some(WindowSize { width: bounds.size.width.as_f32(), height: bounds.size.height.as_f32(), maximized });
        self.resizing = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(RESIZED).await;
            cx.update(|cx| {
                let prefs = stores(cx).prefs.clone();
                if prefs.read(cx).window != size {
                    prefs.update(cx, |prefs, cx| prefs.change(|prefs| prefs.window = size, cx));
                }
            });
        }));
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

    fn on_profiles(&mut self, event: &ProfilesEvent, window: &mut Window, cx: &mut Context<Self>) {
        // They show what belongs to the profile
        window.close_all_dialogs(cx);
        let switched = matches!(event, ProfilesEvent::Switched);
        if switched {
            self.pages.clear();
            self.earlier.clear();
            (self.shown, self.failed, self.loading) = (None, None, false);
            // No answer that is still on its way is wanted
            self.request += 1;
            stores(cx).library.clone().update(cx, |library, cx| library.forget(cx));
            self.top_bar.update(cx, |bar, cx| bar.clear(window, cx));
        }
        if is_covered(cx) {
            self.lock.update(cx, |lock, cx| lock.prepare(window, cx));
        } else {
            window.focus(&self.resting, cx);
        }
        if switched || self.pages.is_empty() {
            // It may have been closed until now, so only now its choice is known
            let start = place_of(stores(cx).player.read(cx).preferences().start);
            stores(cx).router.clone().update(cx, |router, cx| router.restart(start, cx));
        } else {
            self.visit(cx);
        }
        cx.notify();
    }

    fn page(&self, visit: Visit) -> Option<&Entity<Page>> {
        self.pages.iter().find(|kept| kept.visit == visit).map(|kept| &kept.page)
    }
    /// Shows the place the router is at, fetching it if it isn't there anymore.
    fn visit(&mut self, cx: &mut Context<Self>) {
        if is_covered(cx) {
            return;
        }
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
        let api = stores(cx).api.clone();
        let kept = (!quiet && self.earlier.iter().any(|page| page.visit == visit)).then(|| api.kept_page(visit));
        cx.spawn(async move |this, cx| {
            let kept = match kept {
                Some(kept) => kept.await,
                None => None,
            };
            let answer = match kept {
                Some(parts) => Ok(parts),
                None => {
                    // As it is now, so not where it was scrolled to
                    let _ = this.update(cx, |this, _| this.earlier.retain(|page| page.visit != visit));
                    let (endpoint, body) = place.request();
                    let answer = api.post_page(endpoint, body, visit).await;
                    answer.map(|answer| vec![Part { continuation: None, answer }])
                }
            };
            let _ = this.update(cx, |this, cx| {
                if this.request != request {
                    return;
                }
                this.loading = false;
                match answer {
                    Ok(parts) => this.show(visit, place.is_search(), parts, cx),
                    Err(error) => this.failed = Some((visit, error.to_string().into())),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn reload_sections(&mut self, token: String, cx: &mut Context<Self>) {
        self.request += 1;
        self.loading = true;
        let (request, visit) = (self.request, stores(cx).router.read(cx).visit());
        let answer = stores(cx).api.post::<PageResponse>("browse", json!({ "continuation": token }));
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                if this.request != request {
                    return;
                }
                this.loading = false;
                match answer {
                    Ok(answer) => {
                        if let Some(page) = this.page(visit) {
                            page.clone().update(cx, |page, cx| page.reload(answer, &token, cx));
                        }
                    }
                    // What was there still is
                    Err(error) => toast(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn show(&mut self, visit: Visit, search: bool, parts: Vec<Part<PageResponse>>, cx: &mut Context<Self>) {
        let mut parts = parts.into_iter();
        let Some(Part { answer, .. }) = parts.next() else { return };
        self.failed = None;
        self.shown = Some(visit);
        if let Some(page) = self.page(visit) {
            page.clone().update(cx, |page, cx| page.replace(answer, cx));
            return;
        }
        let page = cx.new(|cx| Page::new(Setting::Window { search, visit }, answer, cx));
        if let Some(at) = self.earlier.iter().position(|page| page.visit == visit) {
            let position = self.earlier.remove(at);
            page.update(cx, |page, cx| page.resume(parts, position, cx));
        }
        cx.observe(&page, |this, _, cx| {
            this.update_top_bar(cx);
            this.remember(cx);
        })
        .detach();
        self.pages.push(Kept { visit, page });
        if self.pages.len() + self.earlier.len() > KEPT {
            if self.earlier.is_empty() { drop(self.pages.remove(0)) } else { drop(self.earlier.remove(0)) }
        }
        self.remember(cx);
    }
    /// Something in the library changed: refetch in place, without losing the place in the page.
    fn refresh(&mut self, with_home: bool, cx: &mut Context<Self>) {
        if is_covered(cx) {
            return;
        }
        let router = stores(cx).router.read(cx);
        let visit = router.visit();
        let home = router.place().is_home();
        // Home is long and doesn't depend on most edits; refetching would throw away its loaded shelves
        let keeps = |other| other == visit || Some(other) == self.shown || !with_home && router.was_home(other);
        self.pages.retain(|kept| keeps(kept.visit));
        self.earlier.retain(|page| keeps(page.visit));
        self.remember(cx);
        if with_home || !home {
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
        let name = name.filter(|_| player.is_playing() || !is_covered(cx));
        let title = name.map_or("Avocado".to_owned(), |name| format!("{name} | Avocado"));
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
    }

    fn notice(&self, bottom: f32, cx: &App) -> Option<AnyElement> {
        let theme = cx.theme();
        let text = stores(cx).notices.read(cx).current()?.clone();
        let notice = div()
            .id("notice")
            .test_support()
            .role(Role::Status)
            .aria_label(text.clone())
            .absolute()
            .left_6()
            .bottom(u(bottom))
            .max_w(px(480.))
            .px_6()
            .py_4()
            .rounded(theme.radius)
            .bg(theme.foreground)
            .text_color(theme.background)
            .text_sm()
            .child(text);
        Some(notice.into_any_element())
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

fn is_covered(cx: &App) -> bool {
    stores(cx).profiles.read(cx).cover().is_some()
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
        if is_covered(cx) {
            let shell = shell.key_context(CONTEXT).track_focus(&self.resting);
            let shell = actions::handle_sound(shell, &self.resting).on_action(|_: &CloseWindow, window, _| window.remove_window());
            return shell.child(self.lock.clone()).children(self.notice(24., cx));
        }
        let watching = stores(cx).router.read(cx).watching();
        let playing = stores(cx).player.read(cx).current().is_some();
        let bar = if playing { metrics.player_bar } else { 0. };
        let sheet = watching.then(|| {
            let motion = Animation::new(Duration::from_millis(if self.settled { 1 } else { 300 })).with_easing(ease_out_quint());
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
            .children(self.notice(bar + 24., cx))
    }
}
