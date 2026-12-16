# braint — 0.2 Refactor & Implementation Plan

This plan translates the 0.1 codebase audit and the 0.2 `PRODUCT.md` / `ARCHITECTURE.md` into an ordered execution roadmap (alpha milestone `0.2`, building toward the `1.0` release). Every task explicitly notes what to **port**, **refactor**, or **build new**.

---

## Summary of Major Refactors from 0.1

| Area | 0.1 State | 0.2 Target |
|---|---|---|
| **HLC Clock** | `AtomicU32` counter + raw `SystemTime` (no `receive()`, can move backward) | Packed `AtomicU64` (48-bit ms + 16-bit counter) with lock-free CAS `now()` + `receive()` |
| **Storage** | Module inside `braint-daemon`, `Arc<tokio::sync::Mutex>`, JSON blob tags, hard deletes, non-atomic writes | Standalone `braint-storage` crate, dedicated writer actor + WAL readers, normalized `entry_tags`, tombstones, single-tx commits + `sync_ops` + FTS5 |
| **Projects** | Single `Option<ProjectId>` column | Multi-valued `project:<name>` principal tag in `entry_tags` |
| **Transport** | `interprocess` UDS JSON-RPC (`braint-client` + `daemon::server`) | `axum` HTTP/WS server + typed `braint-api` crate (serves CLI, TUI, Desktop/Web, MCP, Sync) |
| **Voice & Pending** | `Source::Voice`, `pending.rs`, Voxtype `"to do"` parser hack, `confirm`/`cancel` commands | Dropped from core (external voice apps connect via MCP) |
| **Verbs & CLI** | 20 overlapping subcommands (`ingest`, `capture`, `todo`, `tasks cancel`, `update`, `retype`, etc.); full UUIDs required | ~10 clean commands (`idea`, `task`, `note`, `done`, `cancel`, `status`, `edit`, `tag`, `rm`, `link`, `ls`, `find`, `show`, `focus`, `doc`, `sync`) + short ID prefixes + `$EDITOR` |
| **Scheduler** | Double activity logging, `monthly` spawns daily, DST `.single().expect()` panic, misses laptop sleep | Startup + 5-min tick, exact calendar matching (`repeat:`), single atomic tx |
| **Plugins** | Framing duplicated 3×; plugins fabricate full `Entry` with own `DeviceId`/`HLC` | NDJSON (`\n`-delimited JSON-RPC 2.0) over stdio; plugins return `EntryDraft` / `EntryPatch` stamped by daemon |
| **Documents** | Mixed into future markdown-on-disk speculation | Dedicated `document_refs` + pluggable `DocumentProvider` (`local_fs` + `s3`) |
| **TUI (`ratatui`)** | String-serialized RPC hacks (`format!("tag {} ...")`), 6+ overlapping overlay booleans, O(N) per-frame filtering, no projects/triage/docs | Typed client API, single `Overlay` enum, cached view models, Project/Focus sidebar, Quick Capture & Scratch Triage wizard, Documents view, configurable keybinds |

---

## Phase 0 — Cleanup & Workspace Restructure

Goal: Clean the Cargo workspace and remove 0.1 deadweight before writing 0.2 logic.

- [x] Update root `Cargo.toml` workspace members:
  * Keep: `braint-proto`, `braint-core`, `braint-daemon`, `braint-cli`, `braint-plugin-sdk`, `braint-plugin-hello`
  * Rename: `braint-client` → `braint-api`
  * Add: `braint-storage`, `braint-sync` *(and `braint-app` in Phase 6)*
  * Remove `interprocess` dependency; add `axum`, `reqwest`, `tokio-tungstenite`, `rmcp`, `object_store` (as phases need them).
- [x] Delete 0.1 voice/pending artifacts: `daemon/src/pending.rs`, `daemon/src/handler/confirm.rs`, `cli/src/commands/confirm.rs`, `cli/src/commands/cancel.rs`, `examples/voxtype-route-a/`.
- [x] Remove custom binary length-prefixed framing duplicates and switch subprocess plugin (and temporary UDS) JSON-RPC transport to NDJSON (`\n`-delimited JSON lines).

---

## Phase 1 — Core Domain & Sync-Ready Storage (`proto` + `core` + `storage`)

Goal: Solid, 100%-tested foundation reusable by both host daemons and mobile.

### `braint-proto`
- [ ] Replace `HybridLogicalClock { physical_ms, logical, device_id }` with packed `Hlc(u64)` + `DeviceId(Uuid)` + `HlcStamp { hlc: Hlc, device: DeviceId }`.
- [ ] Redesign `Entry`: add `title` + `body`, drop single `project: Option<ProjectId>` (now `project:` tags), add `status: Option<TaskStatus>`, `deleted_at: Option<Hlc>`, `tags: Vec<String>`.
- [ ] Restrict `LinkType` to canonical directions only (`ParentOf`, `Blocks`, `RelatesTo`) + helper `LinkDirection` for display (`child_of`, `blocked_by`).
- [ ] Add `DocumentRef`, `SyncOp`, `SyncOpKind`, `VectorWatermark`, `PluginEntryDraft`, and typed REST/WS request & response DTOs.

### `braint-core`
- [ ] Implement real lock-free `HlcClock` using `AtomicU64` (UTC-0 epoch ms + 16-bit counter) with `now()` + `receive(remote)` + 60s max future-drift sanity guard, with unit tests for monotonic advance, same-ms counter increment, backward clock jump, and remote causal merge.
- [ ] Port and simplify `parse/verb.rs`:
  * Drop Voxtype `"to do"` hack and `capture` as separate kind.
  * Support only `idea` *(default)*, `task`, `note` (+ `todo` alias), `done`, `cancel`, `status`, `edit`, `tag`, `rm`, `link`, `unlink`, `focus`.
  * Standardize `repeat:` (replacing `recurring:`).
  * Allow **multiple** `project:` tokens per invocation.
  * Support `+tag` / `-tag` syntax for `tag` and `edit`.
- [ ] Implement pure `merge::apply_op(...)` engine (LWW per field by `(hlc, device_id)`, Add-Wins tags & links, tombstones).
- [ ] Implement pure `recurrence::should_spawn(rule, today, last_spawn_date)` handling `daily`, `weekdays`, `weekly`, `monthly` accurately.

### `braint-storage`
- [ ] Create standalone `braint-storage` crate with migration `0001_init.sql` (`entries`, `entry_tags`, `entry_links`, `document_refs`, `sync_ops`, `sync_peers`, `activity_log`, `scheduler_state`, `search_fts`).
- [ ] Build dedicated OS-thread writer actor (`StorageHandle` via `mpsc` + `oneshot`) + WAL read connection pool.
- [ ] Wrap every local write in **one atomic SQLite transaction** (`state + search_fts + activity_log + sync_ops`).
- [ ] Implement short-ID hex prefix resolution (`resolve_id_prefix`), FTS5 search + normalized tag/project/date filters, and `list_recurring_templates` via indexed `entry_tags` query (no full-table scan).
- [ ] Port and expand unit tests (roundtrip, FTS5 search, soft-delete tombstones, tag OR-Set re-add after remove, op-log emission, prefix resolution).

---

## Phase 2 — `axum` Daemon, Typed Client & Simplified CLI

Goal: Daily-usable daemon + fast terminal workflow over HTTP/WS.

### `braint-daemon`
- [ ] Replace `interprocess` UDS server with `axum` router (`/api/v1/entries`, `/api/v1/ingest`, `/api/v1/search`, `/api/v1/activity`, `/api/v1/events` WebSocket).
- [ ] Add optional bearer-token middleware for non-loopback binds (Tailscale/LAN).
- [ ] Refactor recurring scheduler: run on startup + 5-min interval, use user-configured timezone, deterministic UUIDv5 spawn IDs (`template_id + date`), `braint-core::recurrence`, commit once atomically (fixing the 0.1 double activity log).
- [ ] Port E2E tests (`ingest`, `crud`, `lifecycle`, `link`, `review`, `subscribe`) against ephemeral localhost `axum` test server.

### `braint-api`
- [ ] Replace old UDS `braint-client` with typed async HTTP (`reqwest`) + WebSocket (`tokio-tungstenite`) `braint-api` crate with automatic reconnect.

### `braint-cli` (One-Shot CLI)
- [ ] Simplify `args.rs` from 20 subcommands to the clean command set (`idea`, `task`, `note`, `done`, `cancel`, `status`, `edit`, `tag`, `rm`, `link`, `unlink`, `ls`, `find`, `show`, `focus`, `doc`, `sync`).
- [ ] Support short ID prefixes on all `<id>` arguments.
- [ ] Add `$EDITOR` fallback when running `braint note` or `braint edit <id>` without inline text.
- [ ] Keep `--json` NDJSON output and add shell completion generation (`clap_complete`).

---

## Phase 3 — Embedded MCP Server & Document Providers

Goal: Connect Antigravity / Claude Desktop and decouple project documents from core entries.

### Embedded MCP (`/mcp`)
- [ ] Mount `rmcp` Streamable HTTP server inside `braint-daemon` at `/mcp`.
- [ ] Implement MCP tools: `create_idea`, `create_task`, `create_note`, `update_entry`, `set_status`, `tag_entry`, `link_entries`, `search_entries`, `list_tasks`, `breakdown_task`, `save_document`, `read_document`, `list_documents`.
- [ ] Implement MCP resources: `braint://today`, `braint://scratch`, `braint://focus`, `braint://projects/{name}`.
- [ ] Test end-to-end with Antigravity / Claude Desktop (read tasks → break down → save Markdown spec to project → link to task).

### Document Providers
- [ ] Define `DocumentProvider` trait and multi-provider registry + MIME/glob routing rules in `braint-daemon`.
- [ ] Implement first provider (`local_fs`: organized project Markdown folders + debounced `notify` watcher updating `content_hash`, `summary`, and `search_fts`).
- [ ] Add second provider (`s3` via `object_store`, compatible with MinIO on homelab, R2, AWS S3) for media/binary files & cross-device access + local cache.
- [ ] Expose `/api/v1/documents/*` routes and `braint doc save|get|ls|link|rm` CLI commands.

---

## Phase 4 — TUI Overhaul (`braint-cli::tui`)

Goal: Turn the 0.1 TUI from a rough prototype into a fast, cohesive daily workspace.

- [ ] **Kill stringly-typed RPCs:** Replace all `format!("tag {} ...")` / `METHOD_INGEST` hacks with typed `braint-api` calls.
- [ ] **Fix state architecture:** Replace flat modal booleans (`review_open`, `link_overlay_open`, `assign_mode`, `detail_entry`, `tag_remove_active`, `delete_confirm`) with a single `active_overlay: Option<Overlay>` enum.
- [ ] **Eliminate per-frame allocations:** Maintain cached filtered/sorted view slices invalidated only on state/filter changes instead of rebuilding and lowercasing `Vec<&Entry>` every render tick.
- [ ] **Redesign layout around the Core Loop:**
  * Add a **Projects & Focus sidebar** (select project or `All` / `Scratch`, toggle Focus Lens with `scope:always` items visibly pinned).
  * Separate **Scratch** (truly untriaged items) from **Tasks / Today**, **Notes**, and **Documents** (with linked doc preview).
  * Add a dedicated **Quick Capture modal** (`n` / `c`) instead of squeezing capture into a 1-line `:` footer.
  * Add an **Interactive Scratch Triage mode** (`T`) stepping through untriaged entries one by one (assign project, kind, `when:today`, tags, or drop).
- [ ] **Simplify navigation & UX:**
  * Replace awkward `^h/^l/^j/^k` chords with clean `1-4` view tabs + `Tab` pane switch + Vim `j/k` everywhere, configurable in `config.toml`.
  * Add multi-select (`Space`) for batch `done` / `tag` / `delete`.
  * Keep the good parts from 0.1: color themes (`violet`/`gruvbox`/`nord`), optional subtle `tachyonfx` accents, and `tui_render.rs` snapshot tests.

---

## Phase 5 — Multi-Device P2P Sync (`braint-sync`)

Goal: Seamless offline-first sync across laptop, desktop, and homelab (with homelab-offline resilience).

- [ ] Implement `/sync/v1/exchange` (batch pull/push) and `/sync/v1/stream` (live WS op push) in `braint-daemon`.
- [ ] Build `SyncEngine` in `braint-sync` implementing the hybrid trigger model: debounced live push on local commit, exponential backoff reconnect when offline, watermark catch-up on connect/startup/mobile-open, and 5–10 min periodic safety reconcile.
- [ ] Write deterministic multi-peer simulation tests:
  * Concurrent offline field edits (LWW convergence)
  * Concurrent offline tag adds/removes (Add-Wins convergence)
  * Offline delete vs. edit (tombstone convergence)
  * Transitive sync: `Peer C (Mobile) ↔ Peer A (Laptop) ↔ Peer B (Homelab)` while Homelab was down.
- [ ] Add `braint sync status` / `braint sync now` CLI commands and live sync status indicator in TUI topbar.

---

## Phase 6 — Dioxus Clients (`braint-app`)

Goal: Unified visual app on Desktop, Web, and offline-first Mobile.

- [ ] Scaffold `braint-app` (`Dioxus`) sharing `braint-proto` and `braint-core`.
- [ ] **Desktop & Web target:** Connects to local or Tailscale `braintd` via `braint-api` (REST + WS live updates).
- [ ] **Mobile target (Android / iOS):** Embeds `braint-core` + `braint-storage` + `braint-sync` directly in-process:
  * Local SQLite DB for instant offline capture, browsing, and task completion.
  * Foreground sync on app open / pull-to-refresh against any reachable peer (homelab first, fallback to laptop/desktop over Tailscale/LAN).
  * On-demand document viewing via S3 provider (or cached summaries offline).
- [ ] Core views: Quick Capture, Scratch Triage, Today + Focus Lens, Projects, Linked Documents, Activity/Sync indicator.

---

## Phase 7 — Host Plugins, Event Bus & Automated Task Actions

Goal: Let tasks trigger real background work on your desktop and homelab.

- [ ] Update `braint-plugin-sdk` to return `PluginAction` drafts (`CreateEntry`, `UpdateEntry`, `AttachDocument`, `Notify`) stamped by `braintd` over NDJSON stdio JSON-RPC.
- [ ] Add manifest capability declarations (`read_entries`, `write_entries`, `read_docs`, `write_docs`, `network`).
- [ ] Build in-process Event Bus with causality headers (`event_id`, `parent_event_id`, `chain_id`, `chain_depth`) and recursion guards (max depth 5 + 60s dedup window).
- [ ] Implement host task-claiming (`claimed_by:<host>`) so tasks added on mobile (e.g., `#research` or `action:*`) are cleanly picked up and executed once by your homelab daemon, saving results back as linked documents.
- [ ] Build first real reference plugin (e.g., a task-action runner or external issue-tracker sync).

---

## Verification Gate (Required After Every Phase)

Before marking any phase complete, all four checks must pass cleanly:

```bash
cargo build --workspace
cargo test --workspace
cargo clippy --workspace -- -D warnings
cargo fmt -- --check
```
