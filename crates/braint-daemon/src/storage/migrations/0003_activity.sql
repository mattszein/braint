CREATE TABLE activity (
  seq           INTEGER PRIMARY KEY AUTOINCREMENT,
  ts_ms         INTEGER NOT NULL,
  change        TEXT NOT NULL,
  entry_id      BLOB NOT NULL,
  kind          TEXT NOT NULL,
  body_preview  TEXT NOT NULL,
  project       TEXT
) STRICT;

CREATE INDEX idx_activity_ts ON activity(ts_ms DESC);
