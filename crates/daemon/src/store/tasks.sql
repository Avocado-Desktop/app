-- Work that takes longer, step by step, so that it can go on after an end at any point.
CREATE TABLE task (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    -- going, paused, stopped or done
    state TEXT NOT NULL
) STRICT;
CREATE TABLE task_step (
    task_id INTEGER NOT NULL REFERENCES task (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    item TEXT NOT NULL,
    -- 0: still to do, 1: done, 2: failed
    state INTEGER NOT NULL DEFAULT 0,
    problem TEXT,
    PRIMARY KEY (task_id, position)
) STRICT;
CREATE INDEX task_step_by_state ON task_step (task_id, state);
