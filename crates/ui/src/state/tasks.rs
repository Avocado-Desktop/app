use std::{collections::HashSet, sync::Arc};

use avocado_daemon::protocol::{Task, TaskId, TaskKind};
use gpui_kit::{Context, EventEmitter};

/// One that was going on is finished.
pub struct TaskFinished;

/// What the background process works on.
#[derive(Default)]
pub struct Tasks {
    all: Arc<Vec<Task>>,
    /// Those whose problems are listed.
    unfolded: HashSet<TaskId>,
}
impl EventEmitter<TaskFinished> for Tasks {}
impl Tasks {
    pub fn all(&self) -> &[Task] {
        &self.all
    }
    /// Those that the listener should know of without looking for them.
    pub fn notable(&self) -> impl Iterator<Item = &Task> {
        self.all.iter().filter(|task| !task.routine && (!task.is_finished() || task.failed > 0))
    }
    /// The one of this kind that is being done, or is next.
    pub fn under_way(&self, kind: TaskKind) -> Option<&Task> {
        self.all.iter().rfind(|task| task.kind == kind && !task.is_finished())
    }
    pub fn is_unfolded(&self, id: TaskId) -> bool {
        self.unfolded.contains(&id)
    }
    pub fn fold(&mut self, id: TaskId, cx: &mut Context<Self>) {
        if !self.unfolded.remove(&id) {
            self.unfolded.insert(id);
        }
        cx.notify();
    }
    pub fn receive(&mut self, all: Arc<Vec<Task>>, cx: &mut Context<Self>) {
        let before = std::mem::replace(&mut self.all, all);
        let went_on = |id| before.iter().any(|task| task.id == id && !task.is_finished());
        if self.all.iter().any(|task| task.id != TaskId::Components && task.is_finished() && went_on(task.id)) {
            cx.emit(TaskFinished);
        }
        self.unfolded.retain(|id| self.all.iter().any(|task| task.id == *id));
        cx.notify();
    }
}
