-- Whole answers of the server, as they came.
CREATE TABLE page (
    key TEXT PRIMARY KEY,
    stored INTEGER NOT NULL,
    body BLOB NOT NULL
) STRICT;
