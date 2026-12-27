//! What covers the window while its profile is locked. The music goes on, and can be paused and skipped.
use avocado_daemon::protocol::{Command, Cover, Pin, ProfileRequest};
use gpui_kit::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Role, SharedString,
    StatefulInteractiveElement, Styled, Window,
    base::TestSupportExt,
    component::{
        ActiveTheme, TitleBar,
        input::{Input, InputEvent, InputState},
    },
    div, px,
};

use super::{
    parts::{Corners, Pill, Round, disabled, picture, round, text_pill},
    profiles::{self, Form, avatar, name_of},
    top_bar::{Side, window_controls},
};
use crate::{
    actions::send,
    state::{request, stores},
    theme::{TOP_BAR, u},
};

pub struct LockScreen {
    pin: Entity<InputState>,
    busy: bool,
    problem: Option<SharedString>,
}
impl LockScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let stores = stores(cx).clone();
        cx.observe(&stores.player, |_, _, cx| cx.notify()).detach();
        cx.observe(&stores.profiles, |_, _, cx| cx.notify()).detach();
        let pin = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("PIN"));
        cx.subscribe_in(&pin, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.unlock(window, cx),
            InputEvent::Change if this.problem.is_some() => {
                this.problem = None;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        Self { pin, busy: false, problem: None }
    }
    /// For a new lock.
    pub fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = false;
        self.problem = None;
        self.pin.update(cx, |pin, cx| {
            pin.set_value("", window, cx);
            pin.focus(window, cx);
        });
        cx.notify();
    }
    fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pin = self.pin.read(cx).value().to_string();
        if self.busy || pin.is_empty() {
            return;
        }
        self.busy = true;
        self.problem = None;
        cx.notify();
        let answer = stores(cx).api.profiles(ProfileRequest::Unlock(Pin(pin)));
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                // It is not kept, whether it was right or not
                this.pin.update(cx, |pin, cx| pin.set_value("", window, cx));
                if let Err(error) = answer {
                    this.problem = Some(error.to_string().into());
                    this.pin.update(cx, |pin, cx| pin.focus(window, cx));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The other profiles, since a forgotten PIN is only the trouble of one.
    fn others(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let profiles = stores(cx).profiles.read(cx);
        let others = profiles.all().iter().filter(|profile| !profiles.is_current(profile)).map(|profile| {
            let open = ProfileRequest::Open(profile.id.clone());
            div()
                .id(SharedString::from(profile.id.clone()))
                .test_support()
                .role(Role::Button)
                .aria_label(format!("Open {}", profile.name))
                .tab_index(0)
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .w(u(96.))
                .p_2()
                .rounded(theme.radius_lg)
                .border_2()
                .border_color(gpui_kit::transparent_black())
                .hover(|s| s.bg(theme.secondary))
                .focus_visible(|s| s.border_color(theme.ring))
                .on_click(move |_, _, cx| request(open.clone(), cx))
                .child(avatar(profile, 40., cx))
                .child(div().max_w_full().truncate().text_sm().child(profile.name.clone()))
        });
        let others: Vec<_> = others.collect();
        let add = text_pill("add", Pill::Text, "Add profile…", cx).on_click(|_, window, cx| profiles::open(Form::Add, window, cx));
        let row = (!others.is_empty())
            .then(|| div().id("others").flex().flex_wrap().justify_center().gap_2().max_w(u(520.)).max_h(u(208.)).overflow_y_scroll());
        div().flex().flex_col().items_center().gap_2().children(row.map(|row| row.children(others))).child(add)
    }
    fn song(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        let player = stores(cx).player.read(cx);
        let song = &player.current()?.song;
        let (kind, name) = if player.is_playing() { ("PAUSE", "Pause") } else { ("PLAY_ARROW", "Play") };
        let look = Round::of(36., 24.).hover(theme.secondary_hover);
        let by = song.short_byline_text.as_ref().map(|text| text.plain()).unwrap_or_default();
        let text = div()
            .flex_1()
            .min_w_0()
            .text_sm()
            .child(div().truncate().child(song.title.plain()))
            .child(div().truncate().text_color(theme.muted_foreground).child(by));
        let previous = round("previous", "SKIP_PREVIOUS", "Previous", look, cx).tooltip("Previous");
        let next = disabled(round("next", "SKIP_NEXT", "Next", look, cx).tooltip("Next"), !player.status().has_next);
        let bar = div()
            .id("player")
            .test_support()
            .role(Role::Group)
            .aria_label("Player")
            .flex()
            .items_center()
            .gap_2()
            .w(u(420.))
            .max_w_full()
            .p_3()
            .rounded(theme.radius_lg)
            .bg(theme.status_bar)
            .child(div().flex_none().size_10().mr_2().child(picture(song.thumbnail.at_least(100.), Corners::Radius(2.), false, cx)))
            .child(text)
            .child(previous.on_click(|_, _, cx| send(Command::Previous, cx)))
            .child(round("play", kind, name, look, cx).tooltip(name).on_click(|_, _, cx| send(Command::Toggle, cx)))
            .child(next.on_click(|_, _, cx| send(Command::Next, cx)));
        Some(bar.into_any_element())
    }
}

impl Render for LockScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let (profile, cover) = {
            let profiles = stores(cx).profiles.read(cx);
            (profiles.current().cloned(), profiles.cover().cloned())
        };
        let way_in = match cover {
            Some(Cover::Problem(reason)) => {
                let again = profile.as_ref().map(|profile| ProfileRequest::Open(profile.id.clone()));
                div()
                    .child(
                        div().text_center().text_sm().text_color(theme.muted_foreground).child(format!("It couldn’t be opened: {reason}")),
                    )
                    .children(again.map(|again| {
                        text_pill("again", Pill::Filled, "Try again", cx).on_click(move |_, _, cx| request(again.clone(), cx))
                    }))
            }
            _ => {
                let unlock = disabled(text_pill("unlock", Pill::Solid, "Unlock", cx), self.busy);
                let field = Input::new(&self.pin).aria_label("PIN").disabled(self.busy);
                div()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().w(u(220.)).child(field))
                            .child(unlock.on_click(cx.listener(|this, _, window, cx| this.unlock(window, cx)))),
                    )
                    // Keeps its place, so that nothing jumps
                    .child(div().h_5().children(self.problem.clone().map(|problem| {
                        div()
                            .id("problem")
                            .test_support()
                            .role(Role::Alert)
                            .aria_label(problem.clone())
                            .text_sm()
                            .text_color(theme.danger)
                            .child(problem)
                    })))
            }
        };
        let bar = TitleBar::new()
            .h(u(TOP_BAR))
            .bg(gpui_kit::transparent_black())
            .border_color(gpui_kit::transparent_black())
            .window_controls(!cfg!(target_os = "linux"))
            .children(window_controls(Side::Left, window, cx))
            .child(div().flex_1())
            .children(window_controls(Side::Right, window, cx));
        div()
            .id("lock-screen")
            .size_full()
            .flex()
            .flex_col()
            .child(bar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    .gap_4()
                    .px_6()
                    .children(profile.as_ref().map(|profile| avatar(profile, 80., cx)))
                    .children(profile.as_ref().map(|profile| name_of(profile).max_w(px(420.))))
                    .child(way_in.flex().flex_col().items_center().gap_3())
                    .child(self.others(cx)),
            )
            .child(div().flex().flex_none().justify_center().px_6().pb_6().children(self.song(cx)))
    }
}
