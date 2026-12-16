CREATE TABLE entry_links (
  from_entry_id BLOB NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  to_entry_id   BLOB NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
  link_type     TEXT NOT NULL CHECK(link_type IN
    ('relates_to','parent_of','child_of','blocks','blocked_by')),
  created_at_ms INTEGER NOT NULL,
  PRIMARY KEY (from_entry_id, to_entry_id, link_type)
) STRICT;
CREATE INDEX idx_links_from ON entry_links(from_entry_id);
CREATE INDEX idx_links_to   ON entry_links(to_entry_id);
PRAGMA foreign_keys = ON;
