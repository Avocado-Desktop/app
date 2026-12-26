//! Lyrics that follow the song.
use std::time::{Duration, Instant};

use avocado_innertube::LyricsData;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ListAlignment, ListOffset, ListState, ParentElement, Render, Role,
    SharedString, StatefulInteractiveElement, Styled, Task, WeakEntity, Window,
    base::TestSupportExt,
    component::{ActiveTheme, scroll::ScrollableElement},
    div, list,
    prelude::FluentBuilder,
    px, relative,
};

use crate::{state::stores, theme::Typography};

/// Where the current line comes to rest, from the top.
const REST: f32 = 0.4;
/// After scrolling by hand the lyrics stay where they are for this long.
const PATIENCE: Duration = Duration::from_secs(4);
const GLIDE: Duration = Duration::from_millis(350);
const FRAME: Duration = Duration::from_millis(16);
/// Songs are paused, and jump, without a line changing.
const LOOK_AGAIN: f64 = 1.;

struct Line {
    start: Option<f64>,
    text: SharedString,
}

pub struct Lyrics {
    lines: Vec<Line>,
    source: Option<SharedString>,
    list: ListState,
    current: Option<usize>,
    visible: bool,
    scrolled_at: Option<Instant>,
    waiting: Option<Task<()>>,
    gliding: Option<Task<()>>,
}

impl Lyrics {
    pub fn new(data: &LyricsData, cx: &mut Context<Self>) -> Self {
        let line = |line: &avocado_innertube::LyricLine| {
            let words = line.words();
            Line { start: line.start(), text: if words.is_empty() { "♪".into() } else { words.to_owned().into() } }
        };
        let lines: Vec<_> = data.timed_lyrics_data.iter().map(line).collect();
        cx.observe(&stores(cx).player.clone(), |this, _, cx| this.follow(cx)).detach();
        // Below the lines: where they are from
        let list = ListState::new(lines.len() + 1, ListAlignment::Top, px(400.));
        let this: WeakEntity<Self> = cx.weak_entity();
        list.set_scroll_handler(move |_, _, cx| {
            let _ = this.update(cx, |this, _| this.let_go());
        });
        let source = data.source_message.clone().map(Into::into);
        Self { lines, source, list, current: None, visible: false, scrolled_at: None, waiting: None, gliding: None }
    }
    /// It stands still while nobody can see it.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible != visible {
            self.visible = visible;
            self.scrolled_at = None;
            self.current = None;
            self.follow(cx);
        }
    }

    fn let_go(&mut self) {
        self.scrolled_at = Some(Instant::now());
        self.gliding = None;
    }
    fn follow(&mut self, cx: &mut Context<Self>) {
        self.waiting = None;
        if !self.visible {
            self.gliding = None;
            return;
        }
        let player = stores(cx).player.read(cx);
        let (position, speed, moving) = (player.position(), player.status().speed, player.is_playing() && !player.is_waiting());
        let begun = |line: &Line| line.start.is_some_and(|start| start <= position);
        let current = self.lines.iter().rposition(begun);
        if current != self.current {
            let first = self.current.is_none();
            self.current = current;
            let held = self.list.is_scrollbar_dragging() || self.scrolled_at.is_some_and(|at| at.elapsed() < PATIENCE);
            if !held {
                self.center(first, cx);
            }
            cx.notify();
        }
        if !moving {
            return;
        }
        let next = self.lines.iter().filter_map(|line| line.start).find(|start| *start > position);
        let wait = next.map_or(LOOK_AGAIN, |start| ((start - position) / speed.max(0.01)).clamp(0.01, LOOK_AGAIN));
        self.waiting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs_f64(wait)).await;
            let _ = this.update(cx, |this, cx| this.follow(cx));
        }));
    }
    /// Brings the current line to its place.
    fn center(&mut self, at_once: bool, cx: &mut Context<Self>) {
        self.gliding = None;
        let line = self.current.unwrap_or(0);
        let view = self.list.viewport_bounds();
        let Some(bounds) = self.list.bounds_for_item(line).filter(|_| view.size.height > px(0.)) else {
            // Too far away to be measured, or not drawn yet
            return self.list.scroll_to(ListOffset { item_ix: line.saturating_sub(3), offset_in_item: px(0.) });
        };
        let distance = bounds.center().y - view.top() - view.size.height * REST;
        if at_once || cx.reduce_motion() {
            return self.list.scroll_by(distance);
        }
        self.gliding = Some(cx.spawn(async move |this, cx| {
            let (started, mut covered) = (Instant::now(), 0.);
            while covered < 1. {
                cx.background_executor().timer(FRAME).await;
                let time = (started.elapsed().as_secs_f32() / GLIDE.as_secs_f32()).min(1.);
                let eased = 1. - (1. - time).powi(3);
                let step = distance * (eased - covered);
                covered = eased;
                let moved = this.update(cx, |this, cx| {
                    this.list.scroll_by(step);
                    cx.notify();
                });
                if moved.is_err() {
                    return;
                }
            }
        }));
    }

    fn line(&mut self, index: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(Line { start, text }) = self.lines.get(index) else {
            let source = self.source.clone().map(|source| div().text_sm().text_color(theme.muted_foreground).child(source));
            return div().pt_6().pb_12().px_2().children(source).into_any_element();
        };
        let current = self.current == Some(index);
        let line = div()
            .id(("line", index))
            .test_support()
            .px_2()
            .py_2()
            .rounded(theme.radius)
            .display(22.)
            .line_height(relative(1.3))
            .whitespace_normal()
            .text_color(theme.foreground.opacity(if current { 1. } else { 0.45 }))
            .aria_label(text.clone())
            .child(text.clone());
        // Padding, because the list doesn't count margins
        let row = div().when(index == 0, |this| this.pt_4());
        let Some(start) = *start else { return row.child(line).into_any_element() };
        let line = line
            .role(Role::Button)
            .aria_selected(current)
            .tab_index(0)
            .hover(|s| s.text_color(theme.foreground.opacity(if current { 1. } else { 0.8 })))
            .focus_visible(|s| s.bg(theme.secondary))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.scrolled_at = None;
                seek(start, cx);
            }));
        row.child(line).into_any_element()
    }
}
fn seek(to: f64, cx: &mut App) {
    stores(cx).player.clone().update(cx, |player, cx| player.seek(to, cx));
}

impl Render for Lyrics {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lines = list(self.list.clone(), cx.processor(Self::line)).size_full();
        div().id("lyrics").relative().size_full().child(lines).vertical_scrollbar(&self.list)
    }
}
