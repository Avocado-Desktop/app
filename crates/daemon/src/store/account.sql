-- A copy of what a library on a server has.
CREATE TABLE collected (
    -- albums or artists
    kind TEXT NOT NULL,
    position INTEGER NOT NULL,
    id TEXT NOT NULL,
    PRIMARY KEY (kind, position)
) STRICT, WITHOUT ROWID;
-- Plays that the server hasn't been told about. Times are milliseconds since 1970.
CREATE TABLE unsent_play (id INTEGER PRIMARY KEY AUTOINCREMENT, video_id TEXT NOT NULL, at INTEGER NOT NULL) STRICT;
