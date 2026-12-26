-- What the listener did. Times are milliseconds since 1970.
CREATE TABLE rating (video_id TEXT PRIMARY KEY, liked INTEGER NOT NULL, at INTEGER NOT NULL) STRICT;
CREATE TABLE saved (playlist_id TEXT PRIMARY KEY, at INTEGER NOT NULL) STRICT;
CREATE TABLE subscription (artist_id TEXT PRIMARY KEY, at INTEGER NOT NULL) STRICT;
CREATE TABLE own_playlist (id TEXT PRIMARY KEY, title TEXT NOT NULL, description TEXT NOT NULL, at INTEGER NOT NULL) STRICT;
CREATE TABLE own_playlist_song (
    playlist_id TEXT NOT NULL REFERENCES own_playlist (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    video_id TEXT NOT NULL,
    PRIMARY KEY (playlist_id, video_id)
) STRICT;
CREATE TABLE play (id INTEGER PRIMARY KEY, video_id TEXT NOT NULL, at INTEGER NOT NULL) STRICT;
CREATE INDEX play_by_song ON play (video_id);
CREATE TABLE kept (key TEXT PRIMARY KEY, value BLOB NOT NULL) STRICT;
