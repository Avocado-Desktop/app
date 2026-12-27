-- Which file on the disk is which song, and what the server said about it.
CREATE TABLE kept_song (
    id TEXT PRIMARY KEY,
    entry TEXT NOT NULL,
    stored INTEGER NOT NULL
) WITHOUT ROWID;
