//! Tasks and their steps, as they are written down. What they do is not known here.
use rusqlite::{Row, Transaction, params};

use super::Store;

/// Finished tasks that are remembered.
const FINISHED: usize = 20;
/// Of one task, that are told.
const PROBLEMS: usize = 100;

const TODO: u8 = 0;
const DONE: u8 = 1;
const FAILED: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Going,
    Paused,
    Stopped,
    Done,
}
impl Stage {
    fn name(self) -> &'static str {
        match self {
            Self::Going => "going",
            Self::Paused => "paused",
            Self::Stopped => "stopped",
            Self::Done => "done",
        }
    }
    fn of(name: &str) -> Self {
        [Self::Going, Self::Paused, Self::Stopped].into_iter().find(|stage| stage.name() == name).unwrap_or(Self::Done)
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct Saved {
    pub id: i64,
    pub kind: String,
    pub stage: Stage,
    pub done: usize,
    pub failed: usize,
    pub total: usize,
    /// The item, and what went wrong.
    pub problems: Vec<(String, String)>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub position: i64,
    pub item: String,
}

fn put(change: &Transaction, id: i64, stage: Stage) -> rusqlite::Result<bool> {
    Ok(change.execute("UPDATE task SET state = ?2 WHERE id = ?1", params![id, stage.name()])? > 0)
}

impl Store {
    pub fn add_task(&self, kind: &str, items: &[String]) -> bool {
        !items.is_empty()
            && self.transact(|change| {
                change.execute("INSERT INTO task (kind, state) VALUES (?1, 'going')", [kind])?;
                let id = change.last_insert_rowid();
                let mut step = change.prepare("INSERT INTO task_step (task_id, position, item) VALUES (?1, ?2, ?3)")?;
                items.iter().enumerate().try_for_each(|(position, item)| step.execute(params![id, position, item]).map(drop))?;
                Ok(true)
            })
    }
    /// In the order they were added.
    pub fn tasks(&self) -> Vec<Saved> {
        self.read(|profile| {
            let sql =
                "SELECT id, kind, task.state, count(*), count(*) FILTER (WHERE step.state = 1), count(*) FILTER (WHERE step.state = 2)
                FROM task JOIN task_step AS step ON task_id = id GROUP BY id ORDER BY id";
            let mut problems = profile
                .prepare_cached("SELECT item, problem FROM task_step WHERE task_id = ?1 AND state = 2 ORDER BY position LIMIT ?2")?;
            let mut read = |row: &Row| {
                let id = row.get(0)?;
                let stage: String = row.get(2)?;
                let failed: usize = row.get(5)?;
                let problems = if failed == 0 {
                    vec![]
                } else {
                    problems.query_map(params![id, PROBLEMS], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?
                };
                Ok(Saved { id, kind: row.get(1)?, stage: Stage::of(&stage), total: row.get(3)?, done: row.get(4)?, failed, problems })
            };
            profile.prepare_cached(sql)?.query_map([], |row| read(row))?.collect()
        })
    }
    /// What comes next in a task that is going.
    pub fn next_steps(&self, id: i64, count: usize) -> Vec<Step> {
        self.read(|profile| {
            let sql = "SELECT position, item FROM task_step WHERE task_id = ?1 AND state = 0 ORDER BY position LIMIT ?2";
            let read = |row: &Row| Ok(Step { position: row.get(0)?, item: row.get(1)? });
            profile.prepare_cached(sql)?.query_map(params![id, count], read)?.collect()
        })
    }
    /// Each with what went wrong, if anything. `more`: what they led to. After the last one, the task is done, which is answered.
    pub fn finish_steps(&self, id: i64, steps: &[(i64, Option<String>)], more: &[String]) -> bool {
        self.transact(|change| {
            for (position, problem) in steps {
                let state = if problem.is_some() { FAILED } else { DONE };
                let sql = "UPDATE task_step SET state = ?3, problem = ?4 WHERE task_id = ?1 AND position = ?2";
                change.execute(sql, params![id, position, state, problem])?;
            }
            for item in more {
                let next = "SELECT max(position) + 1 FROM task_step WHERE task_id = ?1";
                let sql = format!("INSERT INTO task_step (task_id, position, item) VALUES (?1, ({next}), ?2)");
                change.execute(&sql, params![id, item])?;
            }
            let left = "SELECT EXISTS (SELECT 1 FROM task_step WHERE task_id = ?1 AND state = ?2)";
            let done = !change.query_row(left, params![id, TODO], |row| row.get::<_, bool>(0))?;
            if done {
                put(change, id, Stage::Done)?;
                let old = "DELETE FROM task WHERE id IN
                    (SELECT id FROM task WHERE state IN ('done', 'stopped') ORDER BY id DESC LIMIT -1 OFFSET ?1)";
                change.execute(old, [FINISHED])?;
            }
            Ok(done)
        })
    }
    /// Leaves nothing of it.
    pub fn forget_task(&self, id: i64) {
        self.transact(|change| Ok(change.execute("DELETE FROM task WHERE id = ?1", [id])? > 0));
    }
    /// Only what isn't finished can be paused, resumed or stopped.
    pub fn set_task(&self, id: i64, stage: Stage) -> bool {
        self.transact(|change| {
            let sql = "SELECT count(*) FROM task WHERE id = ?1 AND state IN ('going', 'paused')";
            if change.query_row(sql, [id], |row| row.get::<_, usize>(0))? == 0 { Ok(false) } else { put(change, id, stage) }
        })
    }
    /// What failed once more, and what a stop left undone.
    pub fn retry_task(&self, id: i64) -> bool {
        self.transact(|change| {
            change
                .execute("UPDATE task_step SET state = ?2, problem = NULL WHERE task_id = ?1 AND state = ?3", params![id, TODO, FAILED])?;
            let left = "SELECT EXISTS (SELECT 1 FROM task_step WHERE task_id = ?1 AND state = ?2)";
            if change.query_row(left, params![id, TODO], |row| row.get(0))? { put(change, id, Stage::Going) } else { Ok(false) }
        })
    }
    /// Forgets what is finished.
    pub fn clear_tasks(&self) -> bool {
        self.transact(|change| Ok(change.execute("DELETE FROM task WHERE state IN ('done', 'stopped')", [])? > 0))
    }
}
