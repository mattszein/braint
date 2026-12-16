CREATE TABLE scheduler_state (
  entry_id        BLOB PRIMARY KEY NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  last_spawn_date TEXT NOT NULL
) STRICT;
