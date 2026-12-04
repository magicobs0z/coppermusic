CREATE TABLE IF NOT EXISTS playlists (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS playlist_tracks (
    playlist_id TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    track_id    TEXT NOT NULL,
    track_json  TEXT NOT NULL,
    PRIMARY KEY (playlist_id, position)
);

CREATE UNIQUE INDEX IF NOT EXISTS playlist_tracks_unique
    ON playlist_tracks (playlist_id, track_id);

CREATE TABLE IF NOT EXISTS favorites (
    track_id   TEXT PRIMARY KEY,
    track_json TEXT NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS history (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    track_id   TEXT NOT NULL,
    track_json TEXT NOT NULL,
    played_at  INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS history_played_at ON history (played_at DESC);

CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS accounts (
    provider     TEXT PRIMARY KEY,
    account_json TEXT NOT NULL,
    updated_at   INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS cache_index (
    key       TEXT PRIMARY KEY,
    kind      TEXT NOT NULL,
    bytes     INTEGER NOT NULL,
    last_used INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS cache_index_kind ON cache_index (kind);
