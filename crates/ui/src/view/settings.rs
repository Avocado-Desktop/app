//! What the Settings dialog holds.
use std::time::{Duration, SystemTime};

use avocado_daemon::protocol::{Command, Component, ComponentState, ComponentsCommand, ComponentsState};
use gpui_kit::{
    Anchor, AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window,
    component::{ActiveTheme, menu::DropdownMenu, progress::Progress, switch::Switch},
    div,
    prelude::FluentBuilder,
    px, relative,
};

use super::{
    menu::menu_item,
    parts::{Pill, Round, disabled, round, text_pill},
};
use crate::{actions::send, state::stores, theme::u};

pub fn body(window: &Window, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let state = stores(cx).components.read(cx).state();
    let about = "Small programs that find songs on YouTube. They are kept apart from Avocado, so that they can follow YouTube’s changes.";
    let text = if state.used { about } else { "The catalog has songs of its own, so no components are needed." };
    let section = div()
        .flex()
        .flex_col()
        .child(div().font_weight(FontWeight::MEDIUM).child("Playback components"))
        .child(div().mt_1().text_sm().line_height(relative(1.5)).text_color(theme.muted_foreground).child(text));
    if !state.used {
        return section.into_any_element();
    }
    let rows = div()
        .id("components")
        .mt_4()
        .flex()
        .flex_col()
        // Leaves room for the rest of the dialog
        .max_h((window.viewport_size().height - px(350.)).max(px(110.)))
        .overflow_y_scroll()
        .children(state.components.iter().map(|component| row(component, state.checking, cx)));
    section.child(updates(state, cx)).child(rows).into_any_element()
}

fn updates(state: &ComponentsState, cx: &App) -> Div {
    let theme = cx.theme();
    let automatic = Switch::new("automatic")
        .checked(state.automatic)
        .label("Update automatically")
        .on_change(|on, _, cx| obey(ComponentsCommand::SetAutomatic(*on), cx));
    let checked = match (&state.problem, state.checked) {
        _ if state.checking => "Checking for updates".into(),
        (Some(problem), _) => problem.clone(),
        (None, Some(checked)) => format!("Last checked {}", ago(checked)),
        (None, None) => "Not checked yet".into(),
    };
    let failed = state.problem.is_some() && !state.checking;
    let check = text_pill("check", Pill::Outline, "Check for updates", cx).on_click(|_, _, cx| obey(ComponentsCommand::Check, cx));
    let checked = div().text_sm().text_color(if failed { theme.danger } else { theme.muted_foreground }).child(checked);
    div()
        .mt_4()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(div().flex().flex_col().flex_1().min_w_0().gap_2().child(automatic).child(checked))
        .child(disabled(check, state.checking).flex_none())
}

fn row(component: &Component, checking: bool, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let Component { id, name, purpose, version, previous, size, state } = component;
    let muted = || div().text_sm().text_color(theme.muted_foreground);
    let status = match state {
        ComponentState::Missing => Some("Not installed".into()),
        ComponentState::Downloading(percent) => Some(format!("Downloading, {percent}%")),
        ComponentState::Preparing => Some("Preparing".into()),
        ComponentState::Ready | ComponentState::Failed(_) => None,
    };
    let facts = [version.clone(), size.map(megabytes), status].into_iter().flatten().collect::<Vec<_>>().join(" • ");
    let busy = matches!(state, ComponentState::Downloading(_) | ComponentState::Preparing);
    let progress = busy.then(|| {
        let bar = Progress::new("progress").accessibility_label(name.clone()).h(px(4.)).mt_1();
        if let ComponentState::Downloading(percent) = state { bar.value(f32::from(*percent)) } else { bar.loading(true) }
    });
    let failure = if let ComponentState::Failed(reason) = state { Some(reason.clone()) } else { None };
    let failure = failure.map(|reason| {
        let install = ComponentsCommand::Install(id.clone());
        let again = text_pill("again", Pill::Outline, "Try again", cx).on_click(move |_, _, cx| obey(install.clone(), cx));
        div()
            .mt_1()
            .flex()
            .items_center()
            .gap_4()
            .child(div().flex_1().min_w_0().text_sm().text_color(theme.danger).child(reason))
            .child(disabled(again, checking).flex_none())
    });
    let menu = version.as_ref().filter(|_| !busy && !checking).map(|_| {
        let (id, previous) = (id.clone(), previous.clone());
        round("more", "MORE_VERT", format!("More about {name}"), Round::of(36., 20.), cx).dropdown_menu_with_anchor(
            Anchor::TopRight,
            move |menu, _, _| {
                let install = ComponentsCommand::Install(id.clone());
                let back = previous.as_ref().map(|version| (format!("Switch to {version}"), ComponentsCommand::GoBack(id.clone())));
                menu.min_w(px(242.))
                    .item(menu_item("Reinstall", Some("OFFLINE_DOWNLOAD")).on_click(move |_, _, cx| obey(install.clone(), cx)))
                    .when_some(back, |menu, (label, back)| {
                        menu.item(menu_item(label, Some("ARROW_BACK")).on_click(move |_, _, cx| obey(back.clone(), cx)))
                    })
            },
        )
    });
    div()
        .id(id.clone())
        .flex()
        .flex_none()
        .items_center()
        .gap_4()
        .min_h(u(72.))
        .py_3()
        // For the focus ring of the menu, which the list would cut off
        .pr_1()
        .border_t_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(u(2.))
                .child(div().font_weight(FontWeight::MEDIUM).child(name.clone()))
                .child(muted().child(purpose.clone()))
                .child(muted().child(facts))
                .children(progress)
                .children(failure),
        )
        .child(div().flex_none().w(u(36.)).children(menu))
        .into_any_element()
}

fn obey(command: ComponentsCommand, cx: &App) {
    send(Command::Components(command), cx);
}
fn megabytes(bytes: u64) -> String {
    format!("{} MB", (bytes as f64 / 1e6).ceil())
}
fn ago(seconds: u64) -> String {
    let then = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    let minutes = then.elapsed().unwrap_or_default().as_secs() / 60;
    let (count, unit) = match minutes {
        0 => return "just now".into(),
        1..60 => (minutes, "minute"),
        60..1440 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}
