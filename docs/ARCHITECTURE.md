# braint — Architecture Proposal (0.2)

This document is the technical blueprint for `braint` 0.2: a clean Rust (Edition 2024) architecture built around a `tokio` + `axum` host daemon, a standalone sync-ready SQLite layer (`braint-storage`), pure-Rust HLC op-log sync (`braint-sync`), embedded MCP (`rmcp`), pluggable Document Providers (local FS / S3), host subprocess plugins, and multi-platform clients (`ratatui` + `Dioxus`).

---

## 1. Guiding Principles

1. **Strict dependency direction.** Inner crates (`proto`, `core`, `storage`, `sync`) know nothing about `axum`, `ratatui`, `Dioxus`, or subprocess plugins.
2. **Pure synchronous domain logic.** `braint-core` has zero `tokio`, zero SQLite, and zero network I/O.
3. **One authoritative sync model.** Core structured state syncs via one pure-Rust HLC op-log in SQLite (no `cr-sqlite` C-extension pain, no dual SQLite+Syncthing split-brain). Heavy files live in pluggable Document Providers.
4. **Sync-ready schema from Migration `001`.** Packed `AtomicU64` HLCs, tombstones, normalized Add-Wins tags, canonical directional links, and transactional `sync_ops` are built in from the start.
5. **Typed API first.** CLI, TUI, Dioxus, and MCP use typed request/response endpoints — never flatten structured UI actions back into fake text strings for re-parsing. Verb parsing is reserved for human shorthand input.
6. **Clear Host vs. Mobile boundary.** Desktop/laptop/homelab run `braintd` (HTTP/WS, MCP, plugins, jobs). Mobile embeds `braint-core` + `braint-storage` + `braint-sync` in-process for offline use and foreground sync — no mobile background daemon, no mobile plugins.
7. **Structured errors.** `thiserror` in every library crate; `anyhow` only at binary entrypoints.

---

## 2. System Topology

All devices hold a full local SQLite database of core entries. There is no mandatory master; a homelab optionally acts as an **always-on peer** for scheduled jobs, heavy plugins, AI automations, and reliable sync rendezvous.

```text
┌──────────────────────────────┐        HTTP/WS Sync        ┌──────────────────────────────┐
│   Laptop / Desktop           │◄──── (LAN / Tailscale) ───►│   Homelab (Always-On Peer)   │
│   braintd (tokio + axum)     │                            │   braintd (tokio + axum)     │
│   ├─ /api/v1 (REST + WS)     │                            │   ├─ /api/v1 (REST + WS)     │
│   ├─ /mcp (rmcp HTTP)        │                            │   ├─ /mcp (rmcp HTTP)        │
│   ├─ /sync/v1 (Peer op-log)  │                            │   ├─ /sync/v1 (Peer op-log)  │
│   ├─ braint-storage (SQLite) │                            │   ├─ braint-storage (SQLite) │
│   ├─ Plugins (stdio JSONRPC) │                            │   ├─ Plugins & Jobs          │
│   └─ Doc Providers (FS / S3) │                            │   └─ Doc Providers (FS / S3) │
└───────▲──────────────▲───────┘                            └──────────────▲───────────────┘
        │              │                                                   │
   CLI / TUI       Dioxus App                                    Direct P2P Sync to
   (ratatui)    (Desktop / Web)                                  ANY reachable peer
        │                                                                  │
        └──────────────────────┐                    ┌──────────────────────┘
                               ▼                    ▼
                     ┌────────────────────────────────────────┐
                     │        Mobile App (Dioxus)             │
                     │  Embedded: braint-core + braint-storage│
                     │            + braint-sync (SQLite)      │
                     │  • Full offline read/write             │
                     │  • Foreground sync on open / refresh   │
                     │  • No daemon, no subprocess plugins    │
                     └────────────────────────────────────────┘
```

### Offline Availability Semantics
* **Homelab online:** Phone and laptop sync asynchronously through the homelab even if never online simultaneously.
* **Homelab offline:** Laptop and phone continue working offline and sync **directly** whenever both are reachable on LAN or Tailscale.
* **Both homelab down AND laptop asleep:** Direct P2P requires at least one online peer. Because the sync protocol exchanges self-contained op batches, an optional encrypted S3 op-mailbox transport can be added later if asynchronous no-homelab relay is ever needed.

---

## 3. Tech Stack

| Layer | Choice | Notes |
|---|---|---|
| **Language** | Rust (Edition 2024, resolver 3) | Shared across daemon, CLI/TUI, sync, and GUI |
| **Async Runtime** | `tokio` | Servers, timers, subprocess plugin supervision |
| **HTTP / WS Server** | `axum` | Lean & composable (no `loco-rs`/ORM weight); serves REST, WS, MCP, Sync, Webhooks |
| **MCP Server** | `rmcp` (Streamable HTTP on `/mcp`) | Native client support for Antigravity, Claude Desktop, voice & coding agents |
| **Storage** | `rusqlite` (bundled SQLite, WAL + FTS5) | Zero system dependencies; compiles cleanly to Linux, macOS, Windows, Android, iOS |
| **Sync** | Pure-Rust HLC Op-Log (`braint-sync`) | No C-extension packaging issues; deterministic LWW + Add-Wins OR-Set merges |
| **CLI & TUI** | `clap` + `ratatui` + `crossterm` | One-shot CLI (`--json` NDJSON) + redesigned terminal dashboard |
| **Desktop / Web / Mobile** | `Dioxus` | Single Rust UI codebase; Mobile embeds storage+sync directly |
| **Plugins** | Subprocesses (NDJSON JSON-RPC 2.0 over stdio) | Host-only, crash-isolated, `--manifest` introspection |
| **Document Backends** | `DocumentProvider` trait (`local_fs` + `object_store`/S3) | Local Markdown folders with `notify` watcher + S3/MinIO/R2 |
| **Config** | TOML in XDG config directory | Per-device settings (peers, doc providers, plugins, keybinds) |

---

## 4. Workspace Crate Layout

```text
braint/
├── Cargo.toml
├── docs/
│   ├── IDEA.md
│   ├── PRODUCT.md
│   ├── ARCHITECTURE.md
│   └── PLAN.md
└── crates/
    ├── braint-proto/         # Wire DTOs, IDs, Hlc, SyncOp, PluginManifest (no I/O, no async)
    ├── braint-core/          # Pure domain logic: HlcClock, verb parser, CRDT merge, filters, recurrence
    ├── braint-storage/       # SQLite schema, migrations, FTS5, writer actor thread, op-log queries
    ├── braint-sync/          # Peer watermarks, push/pull op exchange, deterministic op application
    ├── braint-api/           # Typed async HTTP/WS client for CLI, TUI, Desktop/Web Dioxus
    ├── braint-daemon/        # Host binary (braintd): Axum, MCP, plugin host, scheduler, doc providers
    ├── braint-plugin-sdk/    # Builder SDK for subprocess plugins (NDJSON over stdio)
    ├── braint-cli/           # Terminal binary (braint): simplified CLI + redesigned ratatui TUI
    └── braint-app/           # Dioxus GUI (Desktop/Web via braint-api; Mobile via embedded storage+sync)
```

### Dependency Direction
* `braint-proto` → *(zero internal deps)*
* `braint-core` → `braint-proto`
* `braint-storage` → `braint-proto`, `braint-core`
* `braint-sync` → `braint-proto`, `braint-core`, `braint-storage`
* `braint-api` → `braint-proto`
* `braint-plugin-sdk` → `braint-proto`
* `braint-daemon` → `braint-proto`, `braint-core`, `braint-storage`, `braint-sync`
* `braint-cli` → `braint-proto`, `braint-core`, `braint-api`
* `braint-app` → `braint-proto`, `braint-core`, `braint-api` *(desktop/web)* + `braint-storage`, `braint-sync` *(mobile feature)*

---

## 5. Core Data Model & Storage (`braint-storage`)

### 5.1 Hybrid Logical Clock (`braint-core::clock`)
* **Format:** Packed `u64` — upper **48 bits** UTC-0 Unix epoch milliseconds (`SystemTime::now()`), lower **16 bits** logical counter.
* **Timezone independence:** Because Unix epoch milliseconds are always UTC-0 across every OS, devices in different timezones compare HLCs directly with zero offset math. Local timezones are applied only when formatting timestamps for display and when evaluating floating calendar dates (`YYYY-MM-DD` for `when:today`, `due:`, and `repeat:`) using the user's configured timezone.
* **Lock-free state:** Stored in a single `AtomicU64` updated via a `compare_exchange` loop.
* **Two operations:**
  * `now() -> Hlc`: advances physical ms (or increments counter if physical clock did not move forward / stepped backward).
  * `receive(remote: Hlc) -> Result<Hlc>`: merges remote HLC so local causal events are strictly greater than observed remote events. Enforces a max future-drift sanity guard (e.g., `60s`) so a severely misconfigured device clock cannot poison the cluster.
* **Total ordering:** Compare `(hlc, device_id)` lexicographically.

### 5.2 SQLite Schema (`0001_init.sql`)

```sql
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

-- Normalized tags (Add-Wins OR-Set; includes project:<name>, when:*, due:*, repeat:*, #free)
CREATE TABLE entry_tags (
    entry_id    BLOB NOT NULL REFERENCES entries(id),
    tag         TEXT NOT NULL,
    added_hlc   INTEGER NOT NULL,
    removed_hlc INTEGER,                     -- Active iff removed_hlc IS NULL OR added_hlc > removed_hlc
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
    id           BLOB PRIMARY KEY,           -- 16-byte UUIDv7
    provider     TEXT NOT NULL,              -- 'local_fs' | 's3' | plugin id
    uri          TEXT NOT NULL,              -- Provider-relative path or s3 key
    title        TEXT NOT NULL,
    mime_type    TEXT NOT NULL DEFAULT 'text/markdown',
    content_hash TEXT,                       -- SHA-256 of last indexed bytes
    summary      TEXT NOT NULL DEFAULT '',   -- Optional snippet for FTS / mobile preview
    updated_hlc  INTEGER NOT NULL,
    deleted_hlc  INTEGER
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
```

### 5.3 Writer Actor & Transactional Atomicity
* **Dedicated Writer Thread:** `braint-storage` owns one OS thread holding the writable `rusqlite::Connection` and prepared statements, exposed via an async `StorageHandle` (`mpsc` command channel + `oneshot` replies). No `tokio::sync::Mutex` over blocking SQLite calls.
* **Read Pool:** WAL-mode read-only connections serve concurrent queries cleanly.
* **Single-Transaction Mutations:** Every local mutation commits `state table + search_fts + activity_log + sync_ops` atomically in one transaction.
* **Short-ID Prefix Resolution:** `resolve_entry_id(prefix)` queries active UUIDs by hex prefix (rejecting ambiguous prefixes cleanly) so CLI users can pass `a1b2c3`.

---

## 6. Document Provider Architecture

```rust
#[async_trait]
pub trait DocumentProvider: Send + Sync {
    fn id(&self) -> &str;
    async fn put(&self, uri: &str, bytes: &[u8], mime: &str) -> Result<DocumentMeta>;
    async fn get(&self, uri: &str) -> Result<Vec<u8>>;
    async fn delete(&self, uri: &str) -> Result<()>;
    async fn list(&self, prefix: &str) -> Result<Vec<DocumentMeta>>;
}
```

### Multiple Providers & Routing
A single daemon can register **multiple Document Providers simultaneously** (since every `document_refs` row records its own `provider` ID). Config rules route files automatically — for example, `*.md` to `local_fs` and `image/*` or `video/*` to `s3` (with explicit `--provider` override when needed). Implementation starts with one provider (`local_fs`) behind the `DocumentProvider` trait, then plugs in `s3` without schema or API changes.

* **`local_fs` provider:** Reads/writes files under a configured root (e.g., `~/braint-docs/`). A debounced `notify` watcher refreshes `content_hash`, `summary`, and `search_fts` when files are edited in `nvim`, VS Code, or Obsidian.
* **`s3` provider:** Uses `object_store` (compatible with self-hosted MinIO on homelab, Cloudflare R2, AWS S3). Ideal for media (images/videos) and seamless cross-device/mobile document access without running a separate folder sync tool.
* **Plugin providers:** Subprocess plugins can declare document provider capabilities for custom backends later.

---

## 7. Multi-Device Sync Protocol (`braint-sync`)

### When Sync Runs (Hybrid Trigger Model)
Sync is automatic on every change — combining instant push when online with durable catch-up after offline periods:
1. **Live Push (on local commit):** Whenever a local transaction appends to `sync_ops`, `braintd` pushes the new ops (debounced ~200ms) over persistent WebSockets (`/sync/v1/stream`) to all currently connected peers.
2. **Offline Resilience:** If a peer is unreachable, nothing is lost and no per-message retry queue is needed — the `sync_ops` table *is* the durable log. The peer is marked offline and retried with exponential backoff (`5s → 15s → 30s → 60s`).
3. **Catch-up on Connect / Startup / Mobile Open:** Whenever a daemon starts, a peer reconnects, or the mobile app opens in the foreground, it connects to reachable peers (homelab first, fallback to laptop/desktop), exchanges vector watermarks, pulls all missed ops in one batch, and pushes unseen local ops.
4. **Periodic Safety Reconcile:** Every 5–10 minutes, daemons perform a lightweight watermark check in case a WebSocket silently dropped on flaky Wi-Fi/Tailscale.

### How Sync Merges
1. **Vector Watermark Exchange:** Peer A sends `{ origin_device_id -> max_hlc_seen }` to Peer B (`POST /sync/v1/exchange` or persistent WS `/sync/v1/stream`).
2. **Transitive Pull:** Peer B streams all `sync_ops` where `hlc > watermark[device_id]` across *all* origin devices (so `Mobile ↔ Laptop ↔ Homelab` propagates transitively).
3. **Deterministic Merge (`braint-core::merge`):**
   * Scalar entry fields (`title`, `body`, `kind`, `status`): **LWW per field** via `field_hlcs` compared by `(hlc, device_id)` (so concurrent offline edits to different fields on the same task both survive).
   * Tags & links: **Add-Wins Set** (`added_hlc > removed_hlc`).
   * Deletes: **Tombstone (`deleted_hlc`)**.
   * Duplicate `op_id`s are safely ignored (idempotent).
   * Local `HlcClock::receive(op.hlc)` advances on every applied remote op.
4. **Push & Broadcast:** Peer A pushes unseen local ops back; newly applied remote ops emit live events to connected UIs (TUI/Dioxus).
5. **Action Claiming (Mobile → Homelab):** Host plugins/automations that react to synced tasks write a `status:doing` + `claimed_by:<host>` op before running, preventing duplicate execution across multiple hosts.

---

## 8. Daemon HTTP, WebSocket & MCP Surface (`braint-daemon`)

A single `axum` router serves all interfaces:

| Route | Protocol | Purpose |
|---|---|---|
| `/api/v1/entries` & `/api/v1/entries/:id` | REST JSON | Typed CRUD, status transitions, tag +/- patches, links |
| `/api/v1/ingest` | REST JSON | Human shorthand verb parser (CLI quick capture / TUI command bar) |
| `/api/v1/search` | REST JSON | FTS5 + tag/project/kind/status/date queries |
| `/api/v1/documents/*` | REST JSON / Bytes | Manage `document_refs` and stream bytes via Document Providers |
| `/api/v1/activity` | REST JSON | Paginated append-only activity history |
| `/api/v1/events` | WebSocket | Live delta notifications (bounded `1024` channel per subscriber) |
| `/mcp` | Streamable HTTP (`rmcp`) | AI agents (Antigravity, Claude Desktop) and external voice tools |
| `/sync/v1/exchange` & `/sync/v1/stream` | HTTP / WebSocket | Peer-to-peer op-log sync |
| `/webhooks/:plugin` | HTTP POST | Optional inbound plugin triggers |

### Security
* Localhost (`127.0.0.1` / optional UDS) works seamlessly for local CLI/TUI/MCP.
* LAN / Tailscale bind requires a configured per-device bearer token (never exposed to public internet by default).

---

## 9. Host Plugins, Scheduler & Event Bus

### Subprocess Plugins (Host Daemons Only)
* Communicates over NDJSON (`\n`-delimited JSON-RPC 2.0) on stdio — zero binary framing, same convention as stdio MCP, easy to test from bash and implement in any language.
* Self-describes via `<plugin> --manifest` (API version, verbs, subscribed event globs, capabilities, optional document provider).
* **Daemon-stamped drafts:** Plugins return `PluginAction::CreateEntry(EntryDraft)` or `UpdateEntry(EntryPatch)` — `braintd` always stamps `EntryId`, `DeviceId`, `Hlc`, and `sync_ops` so plugins can never corrupt the sync timeline.

### Resilient Recurring Scheduler
* Runs **immediately on daemon startup** and on a lightweight periodic tick (e.g., every 5 minutes) — no fragile `secs_until_midnight().single().expect()` DST panic or missed sleep-overnight spawns.
* Evaluates "today" using the user's configured timezone (so a UTC homelab still spawns at your local midnight).
* Accurate schedule evaluation (`daily`, `weekdays`, `weekly`, `monthly` by day-of-month, plus cron later) gated by `scheduler_state.last_spawn_date`.
* **Deterministic spawn IDs:** Each spawned instance uses a deterministic UUIDv5 derived from `(template_id, spawn_date)` so even if two devices spawn the same recurring task while offline, they merge cleanly into a single task on sync.
* Emits a single transactional commit + activity log + `parent_of` link (fixing the 0.1 double activity logging bug).

### In-Process Event Bus
* Causality headers on every event: `event_id` (UUIDv7), `parent_event_id`, `chain_id`, `chain_depth`, `origin`.
* Recursion protection: hard `chain_depth` cap (`5`) + 60-second `(hook_id, chain_id)` deduplication window.
