//! What goes on in the background, and what became of it.
use avocado_daemon::protocol::{Command, Task, TaskCommand, TaskId, TaskState};
use gpui_kit::{
    Anchor, AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled,
    base::TestSupportExt,
    component::{
        ActiveTheme,
        popover::Popover,
        progress::{Progress, ProgressCircle},
    },
    div,
    prelude::FluentBuilder,
    px,
};

use super::parts::{Pill, Round, nothing_here, round_with, text_pill};
use crate::{actions::send, assets::icon, state::stores, theme::u};

/// In percent, if anybody knows.
fn progress(task: &Task) -> Option<f32> {
    let total = task.total.filter(|total| *total > 0)?;
    let done = if task.id == TaskId::Components { task.done } else { task.done + task.failed };
    Some(done as f32 / total as f32 * 100.)
}
pub fn status(task: &Task) -> String {
    let count = match (task.id, task.total) {
        (_, None) => None,
        (TaskId::Components, Some(_)) => Some(format!("{}%", task.done)),
        (TaskId::Own(_), Some(total)) => Some(format!("{} of {total}", task.done + task.failed)),
    };
    let failed = (task.failed > 0).then(|| format!("{} failed", task.failed));
    let state = match &task.state {
        TaskState::Running => None,
        TaskState::Waiting => Some("Waiting".into()),
        TaskState::Paused => Some("Paused".into()),
        TaskState::Held(reason) => Some(format!("{reason} Trying again soon.")),
        TaskState::Stopped => Some("Stopped".into()),
        TaskState::Done if task.failed > 0 => None,
        TaskState::Done => Some("Done".into()),
    };
    let count = count.filter(|_| task.state != TaskState::Done);
    let parts: Vec<_> = [state, count, failed].into_iter().flatten().collect();
    if parts.is_empty() { "Under way".into() } else { parts.join(" • ") }
}
pub fn bar(task: &Task) -> Progress {
    let bar = Progress::new(SharedString::from(format!("{:?} progress", task.id))).accessibility_label(task.title.clone()).h(px(4.));
    match progress(task) {
        Some(percent) => bar.value(percent),
        None => bar.loading(true),
    }
}

fn row(task: &Task, cx: &App) -> Div {
    let theme = cx.theme();
    let id = task.id;
    let button = |name: &'static str, command: TaskCommand| {
        let label = format!("{name} {}", task.title);
        text_pill(SharedString::from(format!("{id:?} {name}")), Pill::Outline, name, cx)
            .accessibility_label(label)
            .on_click(move |_, _, cx| send(Command::Task(command.clone()), cx))
    };
    let mut buttons = vec![];
    if task.is_finished() {
        if task.failed > 0 || task.state == TaskState::Stopped {
            let name = if task.state == TaskState::Stopped { "Continue" } else { "Try again" };
            buttons.push(button(name, TaskCommand::Retry(id)));
        }
    } else if task.controls {
        buttons.push(match task.state {
            TaskState::Paused => button("Resume", TaskCommand::Resume(id)),
            _ => button("Pause", TaskCommand::Pause(id)),
        });
        buttons.push(button("Stop", TaskCommand::Stop(id)));
    }
    let unfolded = stores(cx).tasks.read(cx).is_unfolded(id);
    let details = (!task.problems.is_empty()).then(|| {
        let name = if unfolded { "Hide details" } else { "Details" };
        text_pill(SharedString::from(format!("{id:?} details")), Pill::Text, name, cx)
            .on_click(move |_, _, cx| stores(cx).tasks.clone().update(cx, |tasks, cx| tasks.fold(id, cx)))
    });
    let text = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(div().truncate().text_sm().font_weight(FontWeight::MEDIUM).child(task.title.clone()))
        .child(div().text_xs().text_color(theme.muted_foreground).child(status(task)));
    let head = div().flex().items_center().gap_2().child(text).children(details).children(buttons);
    let problems = unfolded.then(|| {
        let more = task.failed.saturating_sub(task.problems.len());
        let problems = task.problems.iter().map(|problem| {
            div().flex().flex_col().child(problem.what.clone()).child(div().text_color(theme.muted_foreground).child(problem.why.clone()))
        });
        div()
            .id(SharedString::from(format!("{id:?} problems")))
            .flex()
            .flex_col()
            .gap_2()
            .max_h(u(160.))
            .p_3()
            .rounded(theme.radius)
            .bg(theme.secondary)
            .text_xs()
            .overflow_y_scroll()
            .children(problems)
            .when(more > 0, |this| this.child(format!("And {more} more")))
    });
    div().flex().flex_col().gap_3().px_4().py_3().child(head).when(!task.is_finished(), |this| this.child(bar(task))).children(problems)
}

/// What is going on, then what is finished. Titles are for `group`, which frames the rows.
pub fn lists(group: impl Fn(String, Vec<Div>, &App) -> AnyElement, cx: &App) -> Vec<AnyElement> {
    let tasks = stores(cx).tasks.read(cx).all();
    let rows = |finished: bool| tasks.iter().filter(|task| task.is_finished() == finished).map(|task| row(task, cx)).collect::<Vec<_>>();
    let (going, finished) = (rows(false), rows(true));
    if tasks.is_empty() {
        return vec![nothing_here("Nothing is going on in the background.", cx).into_any_element()];
    }
    let clears = tasks.iter().any(|task| task.is_finished() && task.id != TaskId::Components);
    let clear = clears.then(|| {
        let clear = text_pill("clear", Pill::Text, "Clear finished", cx).on_click(|_, _, cx| send(Command::Task(TaskCommand::Clear), cx));
        div().flex().flex_none().justify_end().child(clear).into_any_element()
    });
    let framed = [("Going on", going), ("Finished", finished)].into_iter().filter(|(_, rows)| !rows.is_empty());
    framed.map(|(title, rows)| group(title.into(), rows, cx)).chain(clear).collect()
}

/// In the top bar, while there is something worth knowing.
pub fn tasks_button(cx: &App) -> Option<AnyElement> {
    let theme = cx.theme();
    let tasks = stores(cx).tasks.read(cx);
    let notable: Vec<_> = tasks.notable().collect();
    let first = notable.iter().find(|task| !task.is_finished()).or(notable.first())?;
    let (picture, label) = if first.is_finished() {
        (icon("INFO_OUTLINE", 24.).text_color(theme.danger).into_any_element(), "Background tasks: some failed".to_owned())
    } else {
        let circle = ProgressCircle::new("tasks-progress").size(u(22.)).color(theme.primary);
        let circle = match progress(first) {
            Some(percent) => circle.value(percent),
            None => circle.loading(true),
        };
        (circle.into_any_element(), format!("Background tasks: {}, {}", first.title, status(first)))
    };
    let trigger = round_with("tasks", picture, label, Round::default(), cx).tooltip("Background tasks");
    let popover = Popover::new("tasks-popover").anchor(Anchor::TopRight).trigger(trigger).content(|_, _, cx| {
        let group = |title: String, rows: Vec<Div>, cx: &App| {
            let title = div().px_4().text_xs().font_weight(FontWeight::MEDIUM).text_color(cx.theme().muted_foreground).child(title);
            div().flex().flex_col().flex_none().child(title).children(rows).into_any_element()
        };
        div()
            .id("tasks-list")
            .test_support()
            .aria_label("Background tasks")
            .flex()
            .flex_col()
            .gap_3()
            .w(u(420.))
            .max_h(u(480.))
            .py_2()
            .overflow_y_scroll()
            .children(lists(group, cx))
    });
    Some(popover.into_any_element())
}
