-- Core lightweight entries: idea | task | note
CREATE TABLE entries (
    id          BLOB PRIMARY KEY,            -- 16-byte UUIDv7
    kind        TEXT NOT NULL,               -- 'idea' | 'task' | 'note'
    title       TEXT NOT NULL,               -- Short primary line (fast list rendering)
    body        TEXT NOT NULL DEFAULT '',    -- Optional extra details
    status      TEXT,                        -- Task only: open|doing|blocked|done|cancelled
    created_hlc INTEGER NOT NULL,
    updated_hlc INTEGER NOT NULL,
    deleted_hlc INTEGER,                     -- Soft-delete tombstone (NULL = active)
    field_hlcs  TEXT NOT NULL DEFAULT '{}'   -- Per-field (hlc, device_id) for LWW merges
);
CREATE INDEX idx_entries_active_updated ON entries(updated_hlc DESC) WHERE deleted_hlc IS NULL;

-- Normalized tags (Add-Wins OR-Set; includes project:<name>, when:*, due:*, repeat:*, #free)
CREATE TABLE entry_tags (
    entry_id    BLOB NOT NULL REFERENCES entries(id),
    tag         TEXT NOT NULL,
    added_hlc   INTEGER NOT NULL,
    removed_hlc INTEGER,                     -- Active iff removed_hlc IS NULL
    PRIMARY KEY (entry_id, tag)
);
CREATE INDEX idx_entry_tags_active ON entry_tags(tag) WHERE removed_hlc IS NULL;

-- Directional links (store canonical direction only; derive inverses on read)
CREATE TABLE entry_links (
    from_id     BLOB NOT NULL,               -- EntryId or DocumentRefId
    to_id       BLOB NOT NULL,               -- EntryId or DocumentRefId
    link_type   TEXT NOT NULL,               -- 'parent_of' | 'blocks' | 'relates_to'
    added_hlc   INTEGER NOT NULL,
    removed_hlc INTEGER,
    PRIMARY KEY (from_id, to_id, link_type)
);
CREATE INDEX idx_entry_links_to ON entry_links(to_id) WHERE removed_hlc IS NULL;

-- Lightweight references to documents stored in pluggable Document Providers
CREATE TABLE document_refs (
    id             BLOB PRIMARY KEY,           -- 16-byte UUIDv7
    provider       TEXT NOT NULL,              -- 'local_fs' | 's3' | plugin id
    uri            TEXT NOT NULL,              -- Provider-relative path or s3 key
    title          TEXT NOT NULL,
    mime_type      TEXT NOT NULL DEFAULT 'text/markdown',
    content_hash   TEXT,                       -- SHA-256 of last indexed bytes
    summary        TEXT NOT NULL DEFAULT '',   -- Optional snippet for FTS / mobile preview
    updated_hlc    INTEGER NOT NULL,
    updated_device BLOB NOT NULL,
    deleted_hlc    INTEGER
);

-- Append-only immutable sync op-log
CREATE TABLE sync_ops (
    op_id        BLOB PRIMARY KEY,           -- UUIDv7
    device_id    BLOB NOT NULL,              -- Origin device UUID
    hlc          INTEGER NOT NULL,
    entity_type  TEXT NOT NULL,              -- 'entry' | 'tag' | 'link' | 'doc_ref'
    entity_id    BLOB NOT NULL,
    op_kind      TEXT NOT NULL,
    payload_json TEXT NOT NULL
);
CREATE INDEX idx_sync_ops_device_hlc ON sync_ops(device_id, hlc);

-- Known sync peers and watermarks
CREATE TABLE sync_peers (
    device_id       BLOB PRIMARY KEY,
    name            TEXT NOT NULL,
    endpoint_url    TEXT,
    last_pulled_hlc INTEGER NOT NULL DEFAULT 0,
    last_seen_ms    INTEGER
);

-- Append-only activity history (strictly separate from entries; survives deletes)
CREATE TABLE activity_log (
    seq         INTEGER PRIMARY KEY AUTOINCREMENT,
    ts_ms       INTEGER NOT NULL,
    device_id   BLOB NOT NULL,
    actor       TEXT NOT NULL,               -- 'cli' | 'tui' | 'app' | 'mcp:<client>' | 'plugin:<name>' | 'scheduler'
    change_type TEXT NOT NULL,
    entity_id   BLOB NOT NULL,
    summary     TEXT NOT NULL
);

-- Local recurring scheduler watermark (per-template last spawn date YYYY-MM-DD)
CREATE TABLE scheduler_state (
    template_id     BLOB PRIMARY KEY,
    last_spawn_date TEXT NOT NULL
);

-- Full-text search index across active entries & document references
CREATE VIRTUAL TABLE search_fts USING fts5(
    entity_id UNINDEXED,
    entity_type UNINDEXED,
    title,
    body
);
