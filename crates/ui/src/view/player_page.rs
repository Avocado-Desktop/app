//! What is playing, large, beside the queue, lyrics and related songs.
use std::{collections::HashMap, rc::Rc, time::Duration};

use avocado_daemon::protocol::{Command, ProfileKind, Shape};
use avocado_innertube::{Endpoint, LyricsData, Renderer, TabRenderer};
use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, AppContext, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled, Window,
    base::TestSupportExt,
    component::{ActiveTheme, tooltip::Tooltip},
    div, ease_in_out, linear_color_stop, linear_gradient,
    prelude::FluentBuilder,
};

use super::{
    lyrics::Lyrics,
    menu::{MenuOf, with_context_menu},
    page::{Page, Setting, absent, fetch, waiting},
    parts::{Corners, Pill, Round, nothing_here, picture, round, text_pill},
    queue::Queue,
    video::Video,
};
use crate::{
    actions::send,
    assets::icon,
    state::{Place, stores},
    theme::{Metrics, TOP_BAR, scrim, u},
};

const UP_NEXT: &str = "Up next";
/// Of the row above the art, with the space below it.
const VIDEO_ROW: f32 = 56.;
/// Of the switch in it, which has two.
const SIDE: f32 = 96.;
const SLIDE: Duration = Duration::from_millis(200);

enum Panel {
    Loading,
    Failed,
    Shown(Entity<Page>),
    Lyrics(Entity<Lyrics>),
}

pub struct PlayerPage {
    selected: SharedString,
    queue: Entity<Queue>,
    panels: HashMap<SharedString, Panel>,
    /// Whose `panels` these are.
    song: Option<String>,
    /// While it is wanted and can be seen.
    video: Option<Entity<Video>>,
    /// To where the switch for it was moved. Only counts for this song, the others go by the settings.
    switched: Option<bool>,
    open: bool,
}

/// Space above and beside, and the width of the second column.
fn measures(metrics: &Metrics) -> (f32, f32, f32) {
    let (y, x, share) = match metrics.width {
        1800.0.. => (64., 96., 0.36),
        1578.0.. => (48., 64., 0.36),
        1364.0.. => (40., 56., 0.36),
        1150.0.. => (32., 56., 0.36),
        936.0.. => (24., 48., 0.40),
        _ => (24., 24., 0.46),
    };
    (y, x, ((metrics.width - metrics.guide - 2. * x) * share).min(800.).floor())
}
pub fn side_width(metrics: &Metrics) -> f32 {
    measures(metrics).2
}

impl PlayerPage {
    /// `tab`: the one that was selected in the last window.
    pub fn new(tab: Option<String>, cx: &mut Context<Self>) -> Self {
        let player = stores(cx).player.clone();
        cx.observe(&player, |this, _, cx| this.follow(cx)).detach();
        let selected = tab.map_or(UP_NEXT.into(), SharedString::from);
        Self { selected, queue: cx.new(Queue::new), panels: HashMap::new(), song: None, video: None, switched: None, open: false }
    }
    pub fn selected(&self) -> &SharedString {
        &self.selected
    }
    pub fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.open != open {
            self.open = open;
            if open {
                self.queue.read(cx).center();
            }
            self.follow(cx);
            self.tell_lyrics(cx);
        }
    }
    /// Whether they can be seen.
    fn tell_lyrics(&self, cx: &mut Context<Self>) {
        for (title, panel) in &self.panels {
            if let Panel::Lyrics(lyrics) = panel {
                let visible = self.open && *title == self.selected;
                lyrics.update(cx, |lyrics, cx| lyrics.set_visible(visible, cx));
            }
        }
    }
    fn wants_video(&self, cx: &App) -> bool {
        self.switched.unwrap_or_else(|| stores(cx).player.read(cx).preferences().video)
    }
    fn follow(&mut self, cx: &mut Context<Self>) {
        let player = stores(cx).player.read(cx);
        let song = player.current().map(|item| item.song.video_id.clone());
        if song != self.song {
            self.song = song;
            self.panels.clear();
            self.video = None;
            self.switched = None;
        }
        let player = stores(cx).player.read(cx);
        let size = player.status().video.filter(|_| self.open && self.wants_video(cx)).map(|Shape { width, height }| (width, height));
        self.video = match (&self.song, self.video.take()) {
            (Some(song), None) => size.map(|size| cx.new(|cx| Video::new(song, size, cx))),
            (_, video) => video.filter(|_| size.is_some()),
        };
        if self.open && self.song.is_some() {
            if stores(cx).player.read(cx).tabs().is_empty() {
                send(Command::RefreshTabs, cx);
            }
            self.load(cx);
        }
        cx.notify();
    }
    fn tab(&self, cx: &Context<Self>) -> Option<Rc<TabRenderer>> {
        let tabs = stores(cx).player.read(cx).tabs();
        tabs.iter().find(|tab| tab.title.as_deref() == Some(&self.selected)).cloned()
    }
    /// Fetches the selected tab, unless its content came along with the song.
    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.tab(cx).filter(|_| !self.panels.contains_key(&self.selected)) else { return };
        let title = self.selected.clone();
        // Comments arrive as an empty list that only says how to ask for more
        let content = tab.content.as_ref().filter(|node| !matches!(node, Renderer::SectionListRenderer(list) if list.contents.is_empty()));
        if let Some(content) = content {
            let content = content.clone();
            let page = cx.new(|cx| Page::of_node(Setting::Panel, content, cx));
            self.panels.insert(title, Panel::Shown(page));
            return;
        }
        let Some(place) = tab.endpoint.as_ref().filter(|e| matches!(e, Endpoint::Browse(_)) && tab.content.is_none()).and_then(Place::of)
        else {
            return;
        };
        self.panels.insert(title.clone(), Panel::Loading);
        let (answer, song) = (fetch(&place, cx), self.song.clone());
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                if this.song != song {
                    return; // Another one is on by now
                }
                let panel = match answer {
                    Ok(page) => match &page.contents {
                        Some(Renderer::ElementRenderer(element)) if element.lyrics().is_some_and(LyricsData::is_timed) => {
                            let element = element.clone();
                            Panel::Lyrics(cx.new(|cx| Lyrics::new(element.lyrics().unwrap_or(&LyricsData::default()), cx)))
                        }
                        _ => Panel::Shown(cx.new(|cx| Page::new(Setting::Panel, page, cx))),
                    },
                    Err(_) => Panel::Failed,
                };
                this.panels.insert(title, panel);
                this.tell_lyrics(cx);
                cx.notify();
            });
        })
        .detach();
    }
    fn select(&mut self, title: SharedString, cx: &mut Context<Self>) {
        self.selected = title;
        self.load(cx);
        self.tell_lyrics(cx);
        cx.notify();
    }
    /// The usual two stay in place before the first tabs arrive, or when a recording has none.
    fn tabs(&self, cx: &Context<Self>) -> Vec<(SharedString, bool)> {
        let tabs = stores(cx).player.read(cx).tabs();
        let mut all = vec![(SharedString::from(UP_NEXT), true)];
        if tabs.is_empty() {
            all.extend([("Lyrics".into(), false), ("Related".into(), false)]);
        }
        all.extend(tabs.iter().map(|tab| (tab.title.clone().unwrap_or_default().into(), !tab.unselectable)));
        all
    }

    fn panel(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.selected == UP_NEXT {
            return self.queue.clone().into_any_element();
        }
        match self.panels.get(&self.selected) {
            Some(Panel::Shown(page)) if !page.read(cx).is_empty() => page.clone().into_any_element(),
            Some(Panel::Lyrics(lyrics)) => lyrics.clone().into_any_element(),
            Some(Panel::Loading) => waiting(cx),
            Some(Panel::Failed) => {
                let retry = text_pill("retry", Pill::Filled, "Try again", cx).on_click(cx.listener(|this, _, _, cx| {
                    this.panels.remove(&this.selected);
                    this.load(cx);
                    cx.notify();
                }));
                nothing_here(format!("{} couldn’t be loaded.", self.selected), cx).child(retry).into_any_element()
            }
            _ => absent(format!("{} not available", self.selected), cx),
        }
    }
    /// Chooses whether to see more than the cover, and how high that is. None where no song has a video.
    fn video_row(&self, cx: &mut Context<Self>) -> Option<(AnyElement, f32)> {
        let stores = stores(cx);
        if stores.profiles.read(cx).current().is_some_and(|profile| profile.kind == ProfileKind::Subsonic) {
            return None;
        }
        let player = stores.player.read(cx);
        let there = player.status().video.is_some();
        let on = there && self.wants_video(cx);
        let failed = self.video.as_ref().is_some_and(|video| video.read(cx).has_failed());
        let theme = cx.theme();
        // Slides over, but only when somebody moves it
        let chosen = div().absolute().top_0().bottom_0().w(u(SIDE)).rounded_full().bg(theme.secondary_active);
        let moving = Animation::new(SLIDE).with_easing(ease_in_out);
        let chosen = if self.switched == Some(on) && !cx.reduce_motion() {
            let slide = move |this: Div, t: f32| this.left(u(SIDE * if on { t } else { 1. - t }));
            chosen.with_animation(if on { "to-video" } else { "to-song" }, moving, slide).into_any_element()
        } else {
            chosen.left(u(if on { SIDE } else { 0. })).into_any_element()
        };
        let side = |text: &'static str, chosen: bool| {
            let color = if chosen { theme.foreground } else { theme.muted_foreground };
            div().relative().flex().flex_1().items_center().justify_center().text_color(color).child(text)
        };
        let switch = div()
            .id("video")
            .test_support()
            .relative()
            .flex()
            .flex_none()
            .w(u(2. * SIDE))
            .h(u(40.))
            .rounded_full()
            .bg(theme.secondary)
            .font_weight(FontWeight::MEDIUM)
            .role(Role::Switch)
            .aria_label("Video")
            .aria_toggled(on.into())
            .child(chosen)
            .child(side("Song", !on))
            .child(side("Video", on))
            .map(|this| {
                if !there {
                    let waiting = player.is_waiting();
                    return this
                        .opacity(0.4)
                        .when(!waiting, |this| this.tooltip(|window, cx| Tooltip::new("This song has no video").build(window, cx)));
                }
                this.tab_index(0)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.secondary_hover))
                    .focus_visible(|s| s.border_2().border_color(theme.ring))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.switched = Some(!on);
                        this.follow(cx);
                    }))
            });
        let height = VIDEO_ROW + if failed { 28. } else { 0. };
        let problem = failed.then(|| {
            let text = "The video couldn’t be loaded.";
            let told = div().id("video-problem").test_support().role(Role::Status).aria_label(text);
            told.text_color(theme.muted_foreground).child(text)
        });
        let row = div().flex().flex_col().flex_none().items_center().gap_2().h(u(height)).text_sm().child(switch).children(problem);
        Some((row.into_any_element(), height))
    }
    fn tab_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let tabs = self.tabs(cx);
        let titles: Rc<Vec<_>> = Rc::new(tabs.iter().filter(|(_, can)| *can).map(|(title, _)| title.clone()).collect());
        let buttons = tabs.into_iter().enumerate().map(|(i, (title, can))| {
            let (selected, titles, to) = (title == self.selected, titles.clone(), title.clone());
            div()
                .id(("tab", i))
                .test_support()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .h_12()
                .px_3()
                .border_b_2()
                .border_color(if selected { theme.foreground } else { gpui_kit::transparent_black() })
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(if selected { theme.foreground } else { theme.muted_foreground })
                .role(Role::Tab)
                .aria_label(title.clone())
                .aria_selected(selected)
                .child(title.to_uppercase())
                .map(|this| {
                    if !can {
                        return this.opacity(0.4);
                    }
                    this.tab_index(0)
                        .hover(|s| s.text_color(theme.foreground))
                        .focus_visible(|s| s.bg(theme.secondary))
                        .on_click(cx.listener(move |this, _, _, cx| this.select(to.clone(), cx)))
                        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                            let at = titles.iter().position(|title| *title == this.selected).unwrap_or(0);
                            let to = match event.keystroke.key.as_str() {
                                "left" => at + titles.len() - 1,
                                "right" => at + 1,
                                _ => return,
                            } % titles.len();
                            cx.stop_propagation();
                            // The focus follows the selection
                            let steps = if to > at { (to - at) as isize } else { -((at - to) as isize) };
                            for _ in 0..steps.abs() {
                                if steps > 0 { window.focus_next(cx) } else { window.focus_prev(cx) }
                            }
                            this.select(titles[to].clone(), cx);
                        }))
                })
        });
        let bar = div().id("tabs").role(Role::TabList).flex().flex_none().border_b_1().border_color(theme.border);
        bar.children(buttons.collect::<Vec<_>>()).into_any_element()
    }
}

impl Render for PlayerPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let metrics = Metrics::of(window, cx);
        let player = stores(cx).player.read(cx);
        let playing = player.is_playing();
        let sheet = div().id("player-page").size_full().bg(theme.background);
        let Some(item) = player.current().cloned() else {
            return sheet.child(if player.status().loading { waiting(cx) } else { absent("Nothing is playing.", cx) });
        };
        let (y, x, side) = measures(&metrics);
        let main = metrics.width - metrics.guide - 3. * x - side;
        let height = metrics.height - TOP_BAR - metrics.player_bar - 2. * y;
        let (row, above) = self.video_row(cx).unzip();
        let room = (height - above.unwrap_or_default()).max(1.);
        // A video has its shape whether it is on or not
        let shape = stores(cx).player.read(cx).status().video.map(|video| video.width as f32 / video.height.max(1) as f32);
        let art = match shape {
            Some(shape) => (main.min(1280.).min(room * shape).max(1.), (main.min(1280.) / shape).min(room).max(1.)),
            None => (main.min(room).clamp(1., 800.), main.min(room).clamp(1., 800.)),
        };
        let video = self.video.clone().map(|video| div().absolute().inset_0().child(video));
        // Would peek out at the edges of the video
        let covered = self.video.as_ref().is_some_and(|video| video.read(cx).is_shown());
        let still = (!covered).then(|| picture(item.song.thumbnail.at_least(1000.), Corners::Radius(8.), true, cx));

        let shade = linear_gradient(180., linear_color_stop(scrim().opacity(0.55), 0.), linear_color_stop(scrim().opacity(0.), 0.3));
        let sign = div().flex().items_center().justify_center().w(u(68.)).h_12().rounded(u(12.)).bg(scrim());
        let veil = div()
            .id("art-play")
            .test_support()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(shade)
            .opacity(0.)
            .group_hover("art", |s| s.opacity(1.))
            .focus_visible(|s| s.opacity(1.))
            .tab_index(0)
            .role(Role::Button)
            .aria_label(if playing { "Pause" } else { "Play" })
            .on_click(|_, _, cx| send(Command::Toggle, cx))
            .child(sign.child(icon(if playing { "PAUSE" } else { "PLAY_ARROW" }, 28.)));
        let close =
            round("close", "EXPAND", "Close player page", Round::default(), cx).tooltip("Close player page (Q)").on_click(|_, _, cx| {
                cx.stop_propagation();
                stores(cx).router.clone().update(cx, |router, cx| router.close_watch(cx));
            });
        let cover = div()
            .id("art")
            .group("art")
            .relative()
            .w(u(art.0))
            .h(u(art.1))
            .rounded(theme.radius_lg)
            .overflow_hidden()
            .children(still)
            .children(video)
            .child(veil)
            .child(div().absolute().top_2().right_2().opacity(0.).group_hover("art", |s| s.opacity(1.)).child(close));
        let cover = with_context_menu(cover, MenuOf::Song(item));
        let panel = div().id("panel").role(Role::TabPanel).aria_label(self.selected.clone()).flex_1().min_h_0().child(self.panel(cx));
        let tabs = self.tab_bar(cx);
        sheet
            .flex()
            .gap(u(x))
            .px(u(x))
            .pt(u(y))
            .child(
                div().flex().flex_col().items_center().justify_center().w(u(main.max(1.))).h(u(height.max(1.))).children(row).child(cover),
            )
            .child(div().flex().flex_col().flex_none().w(u(side)).h_full().child(tabs).child(panel))
    }
}
