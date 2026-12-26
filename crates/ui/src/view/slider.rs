//! The seek and volume bars: thin lines that are easy to hit.
use std::time::Duration;

use gpui_kit::{
    App, Bounds, Context, FocusHandle, Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Render, Role, SharedString, StatefulInteractiveElement, Styled, Task, Window,
    base::TestSupportExt, canvas, component::ActiveTheme, div, prelude::FluentBuilder, px, relative,
};

use super::parts::{clock, tabular};
use crate::{state::stores, theme::u};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Seek,
    Volume,
}
pub struct Slider {
    kind: Kind,
    focus: FocusHandle,
    bounds: Bounds<Pixels>,
    /// Where it is being dragged to, from 0 to 1.
    dragged: Option<f64>,
    /// Where the pointer is, from 0 to 1.
    pointer: Option<f64>,
    hovered: bool,
    ticking: Option<Task<()>>,
}

impl Slider {
    pub fn new(kind: Kind, cx: &mut Context<Self>) -> Self {
        let player = stores(cx).player.clone();
        cx.observe(&player, |this, _, cx| {
            this.tick(cx);
            cx.notify();
        })
        .detach();
        let bounds = Bounds::default();
        let mut this = Self { kind, focus: cx.focus_handle(), bounds, dragged: None, pointer: None, hovered: false, ticking: None };
        this.tick(cx);
        this
    }
    /// The position moves on without anything being reported.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.kind != Kind::Seek || !stores(cx).player.read(cx).is_playing() {
            self.ticking = None;
        } else if self.ticking.is_none() {
            self.ticking = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_millis(250)).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            }));
        }
    }

    pub fn is_in_use(&self) -> bool {
        self.hovered || self.dragged.is_some()
    }
    fn value(&self, cx: &App) -> f64 {
        let player = stores(cx).player.read(cx);
        let status = player.status();
        match self.kind {
            Kind::Seek if status.duration > 0. => player.position() / status.duration,
            Kind::Volume if !status.muted => f64::from(status.volume) / 100.,
            _ => 0.,
        }
    }
    fn set(&self, share: f64, cx: &mut Context<Self>) {
        let kind = self.kind;
        stores(cx).player.clone().update(cx, |player, cx| match kind {
            Kind::Seek => player.seek(share * player.status().duration, cx),
            Kind::Volume => player.set_volume(share as f32 * 100., false, cx),
        });
    }
    fn share(&self, x: Pixels) -> f64 {
        f64::from(((x - self.bounds.left()) / self.bounds.size.width.max(px(1.))).clamp(0., 1.))
    }
    fn drag(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let share = self.share(x);
        self.dragged = Some(share);
        // Loudness is heard while dragging; jumping around in a song would only stutter
        if self.kind == Kind::Volume {
            self.set(share, cx);
        }
        cx.notify();
    }
    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let step = match self.kind {
            Kind::Seek => 5. / stores(cx).player.read(cx).status().duration.max(5.),
            Kind::Volume => 0.05,
        };
        let value = self.value(cx);
        let to = match event.keystroke.key.as_str() {
            "left" => value - step,
            "right" => value + step,
            "home" => 0.,
            "end" => 1.,
            _ => return,
        };
        cx.stop_propagation();
        self.set(to.clamp(0., 1.), cx);
    }
}

impl Render for Slider {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let seek = self.kind == Kind::Seek;
        let value = self.dragged.unwrap_or_else(|| self.value(cx)).clamp(0., 1.) as f32;
        let focused = self.focus.is_focused(window) && window.last_input_was_keyboard();
        let near = self.hovered || self.dragged.is_some() || focused;
        let (color, rest): (Hsla, Hsla) =
            if seek { (theme.primary, theme.secondary_hover) } else { (theme.foreground, theme.foreground.opacity(0.5)) };
        let thickness = if seek && near { 4. } else { 2. };
        let duration = stores(cx).player.read(cx).status().duration;
        let label: SharedString = if seek { "Seek".into() } else { "Volume".into() };

        // Kept clear of the window's edges
        let preview = self.pointer.or(self.dragged).filter(|_| seek && duration > 0.).map(|share| {
            let width = self.bounds.size.width;
            let x = (width * share as f32).clamp(px(24.), (width - px(24.)).max(px(24.)));
            let time = tabular(div().px_2().py_1().rounded(theme.radius).bg(theme.status_bar).text_xs().child(clock(share * duration)));
            div().absolute().bottom_full().left(x - px(24.)).w(px(48.)).flex().justify_center().child(time)
        });
        let this = cx.entity();
        let dragging = self.dragged.is_some();
        let watch = canvas(
            {
                let this = this.clone();
                move |bounds, _, cx| this.update(cx, |this, _| this.bounds = bounds)
            },
            move |_, _, window, _| {
                if !dragging {
                    return;
                }
                // The pointer may leave the bar while dragging
                window.on_mouse_event({
                    let this = this.clone();
                    move |event: &MouseMoveEvent, _, _, cx| this.update(cx, |this, cx| this.drag(event.position.x, cx))
                });
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                    this.update(cx, |this, cx| {
                        if let Some(share) = this.dragged.take() {
                            this.set(share, cx);
                            cx.notify();
                        }
                    });
                });
            },
        );
        div()
            .id(if seek { "seek" } else { "volume" })
            .test_support()
            .relative()
            .w_full()
            .h_4()
            .flex()
            .items_center()
            .track_focus(&self.focus)
            .tab_index(0)
            .role(Role::Slider)
            .aria_label(label)
            .aria_numeric_value(f64::from(value) * if seek { duration } else { 100. })
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(if seek { duration } else { 100. })
            .on_key_down(cx.listener(Self::on_key))
            .on_hover(cx.listener(|this, hovered, _, cx| {
                this.hovered = *hovered;
                if !hovered {
                    this.pointer = None;
                }
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.pointer = Some(this.share(event.position.x));
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                    this.drag(event.position.x, cx);
                }),
            )
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(watch.absolute().size_full())
            .child(div().w_full().h(u(thickness)).bg(rest).child(div().h_full().w(relative(value)).bg(color)))
            .when(near || !seek, |this| {
                let thumb = div().absolute().top(u(2.)).left(relative(value)).ml(u(-6.)).size(u(12.)).rounded_full().bg(color);
                this.child(thumb.when(focused, |thumb| thumb.border_2().border_color(theme.background)))
            })
            .children(preview)
    }
}

/// The time next to the buttons, which moves by itself.
pub struct Clock {
    _ticking: Task<()>,
}
impl Clock {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let player = stores(cx).player.clone();
        cx.observe(&player, |_, _, cx| cx.notify()).detach();
        let ticking = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let ticked = this.update(cx, |_, cx| {
                    if stores(cx).player.read(cx).is_playing() {
                        cx.notify();
                    }
                });
                if ticked.is_err() {
                    return;
                }
            }
        });
        Self { _ticking: ticking }
    }
}
impl Render for Clock {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let player = stores(cx).player.read(cx);
        let text = format!("{} / {}", clock(player.position()), clock(player.status().duration));
        tabular(div().text_xs().text_color(cx.theme().foreground.opacity(0.67)).whitespace_nowrap().child(text))
    }
}
