-- What things are, by their ids on the server. Artists and covers are JSON, in the shape that avocado-library gives them.
CREATE TABLE song (
    video_id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    seconds INTEGER,
    artists TEXT NOT NULL,
    album TEXT,
    album_id TEXT,
    year TEXT,
    cover TEXT,
    explicit INTEGER NOT NULL
) STRICT;
CREATE TABLE album (
    playlist_id TEXT PRIMARY KEY,
    id TEXT NOT NULL,
    title TEXT NOT NULL,
    year TEXT,
    artists TEXT NOT NULL,
    cover TEXT
) STRICT;
CREATE TABLE artist (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    audience TEXT,
    cover TEXT
) STRICT;
CREATE TABLE playlist (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    description TEXT NOT NULL,
    owner TEXT NOT NULL,
    count INTEGER,
    cover TEXT
) STRICT;
