# Architecture — braint

## Guiding Principles

1. **A module is a unit of cohesion.** One file = one responsibility.
2. **Dependency direction is strict.** Inner layers (`core`, `storage`) do not know outer layers (`server`, `CLI`, `TUI`). `daemon` is the adapter layer.
3. **Errors are structured and typed.** `thiserror` in libraries; `anyhow` in binaries only.
4. **Pure logic is sync and testable without tokio.** If a function needs `async`, question whether it belongs in `core`.
5. **Performance by design.** Borrow over clone; zero-copy where natural.
6. **Public API is minimal.** Internal modules stay `pub(crate)`.

## Tech Stack

| Layer | Choice |
|-------|--------|
| Language | Rust (edition 2021) |
| Runtime | tokio |
| IPC | JSON-RPC 2.0 over `interprocess` local sockets (UDS Linux/macOS, Named Pipe Windows) |
| Framing | 4-byte big-endian length prefix |
| Database | rusqlite (bundled), WAL mode |
| CLI output | Human default; `--json` → NDJSON |
| TUI | ratatui + crossterm + tachyonfx |
| MCP | rmcp (Streamable HTTP, embedded in daemon) |
| File watch | notify |
| Config | TOML in XDG config dir |

## Crate Layout

Every crate follows:

```
crates/braint-{name}/
├── Cargo.toml
├── src/
│   ├── lib.rs          # Minimal: re-exports, doc root
│   ├── error.rs        # ONE error enum (thiserror)
│   └── {domain}/       # One directory per major concern
└── tests/
    ├── common/mod.rs   # Shared test helpers
    └── {feature}_test.rs
```

Rules:

- `lib.rs` is a table of contents, not a junk drawer.
- `error.rs` at crate root. All submodules return `crate::error::Result<T>`.
- Unit tests in same file (`#[cfg(test)] mod tests`).
- Integration tests in `tests/`.

### braint-proto — The contract layer

Everything that crosses a crate boundary. No logic, no I/O, no async.

```
src/
├── lib.rs      # Re-export all submodules; version constant
├── entry.rs    # Entry, EntryId, EntryKind, HLC, DeviceId, Source, TagSet
├── jsonrpc.rs  # JsonRpcRequest, JsonRpcResponse, JsonRpcError
└── method.rs   # Method constants + request/response types per method
```

Rules:

- All types derive `Serialize + Deserialize`.
- Newtypes over primitives (`EntryId(Uuid)`, `DeviceId(Uuid)`) prevent accidental mixing.

### braint-core — The domain layer

Pure business logic. No SQLite, no sockets, no tokio.

```
src/
├── lib.rs          # Re-export submodules
├── error.rs        # CoreError (ParseError, ValidationError, ...)
├── parse/
│   ├── mod.rs      # parse_ingest, parse_verb re-exports
│   └── verb.rs     # Verb grammar parser
├── clock.rs        # HLC generation, device ID handling
├── filter.rs       # focus_filter, query builders
└── view.rs         # Read-only views over Entry (TaskView, ...)
```

Rules:

- Every public function is pure or a method on a small struct with explicit state (`Clock`).
- `Clock` is the only mutable state; uses `AtomicU32`, not `Mutex`.
- No `String` allocations in hot paths; parser works on `&str` slices.

### braint-client — The IPC client layer

Connect to daemon, send requests, receive responses. Framing + connection lifecycle.

```
src/
├── lib.rs      # Re-export Client, framing
├── error.rs    # ClientError (Io, Serde, DaemonUnreachable, ...)
├── framing.rs  # Length-prefixed JSON (write_frame, read_frame)
└── client.rs   # Client struct: connect, send_request, close
```

Rules:

- `Client` owns the `LocalSocketStream`. Drop = close.
- `send` is generic over request/response types, bounded by `Serialize`/`DeserializeOwned`.
- No `anyhow`. Structured errors so CLI can choose exit codes.

### braint-daemon — The adapter / runtime layer

Owns async runtime, socket, SQLite, and wiring between them.

```
src/
├── lib.rs              # Re-export public API for tests
├── main.rs             # < 50 lines: init tracing, build deps, call daemon::run()
├── error.rs            # DaemonError (Storage, Io, JsonRpc, ...)
├── config.rs           # DaemonConfig, socket path, db path
├── server/
│   ├── mod.rs          # run(listener, state) → accept loop
│   ├── connection.rs   # One connection: read frame → dispatch → write frame
│   └── state.rs        # Shared daemon state: Arc<RwLock<...>> or channels
├── handler/
│   ├── mod.rs          # Dispatch table: method name → handler fn
│   ├── ingest.rs       # handle_ingest: core::parse + storage::save
│   ├── confirm.rs      # handle_confirm, handle_cancel
│   ├── mutate.rs       # Lifecycle mutations (done, cancel, block, unblock)
│   ├── crud.rs         # view, update, delete, tag, untag
│   └── subscribe.rs    # Subscription registration, notification forwarding
├── storage/
│   ├── mod.rs          # Storage struct, public API
│   ├── connection.rs   # Connection management, WAL, pragmas
│   ├── migrations/     # .sql files, table-driven runner
│   ├── entry.rs        # Entry CRUD: save, get, list, update, delete
│   ├── query.rs        # Query builders, filter application
│   └── activity.rs     # Activity log: record_activity, list_activity
└── plugin/
    ├── mod.rs          # Plugin manager
    ├── lifecycle.rs    # Spawn, crash detection, restart, shutdown
    └── router.rs       # Verb routing to plugins
```

Rules:

- `server::connection` is the ONLY place that knows about framing.
- `handler::mod.rs` is a pure dispatch table. No business logic.
- `storage` is the ONLY place that knows about `rusqlite`.
- Shared state uses `tokio::sync::RwLock` or `mpsc` channels. Never `std::sync::Mutex` in async code.
- Every write goes through a single path so WAL mode assumptions hold.

### braint-cli — The user-facing binary

Parse CLI args, invoke client, print output, launch TUI.

```
src/
├── main.rs             # Arg parsing, CLI/TUI mode gate, dispatch
├── error.rs            # CliError
├── args.rs             # Clap derive structs
├── commands/
│   ├── mod.rs          # dispatch(cmd) → Result<()>
│   ├── ingest.rs
│   ├── confirm.rs
│   └── list.rs
├── output.rs           # Human formatter vs NDJSON formatter
└── tui/
    ├── mod.rs          # Bootstrap, panic hook, event loop
    ├── app.rs          # App state: panels, focus, mode, theme
    ├── event_loop.rs   # tokio::select! on crossterm + notifications
    ├── theme.rs        # Theme struct, presets, color helpers
    ├── panels/         # Panel state modules
    │   ├── mod.rs
    │   ├── scratch.rs
    │   └── activity.rs
    └── widgets/        # Reusable ratatui components
        └── header.rs
```

Rules:

- `main.rs` decides "CLI mode or TUI mode?" then delegates.
- `commands/` handlers return `Result<()>` and print via `output.rs`.
- `output.rs` owns the `--json` flag.
- TUI cleanup: panic hook restores terminal; `Drop` impl on `App` cleans up on exit.

### braint-plugin-sdk — The plugin author layer

Everything a plugin author needs. Subprocess plumbing, manifest generation, builder API.

```
src/
├── lib.rs          # Plugin struct, dispatch loop, --manifest handling
├── error.rs        # PluginSdkError
└── transport.rs    # JSON-RPC over stdio framing
```

Rules:

- Shares framing logic with `client` (copy, don't depend — plugins shouldn't depend on client crate).
- Builder API: `Plugin::new("name", "0.1.0").verb("verb_name", "description", takes_entry_id, handler).run()`
- `--manifest` flag built-in: if argv contains `--manifest`, print manifest JSON and exit before user code runs.
- No proc macros. Manifest is built at runtime from the `Plugin` builder calls.

## Naming Conventions

| Thing | Rule | Example |
|-------|------|---------|
| Crate | `braint-{name}` | `braint-daemon` |
| Binary | `braintd` (daemon), `braint` (cli) | — |
| Module file | `snake_case.rs` | `entry.rs`, `jsonrpc.rs` |
| Struct | `PascalCase` | `JsonRpcRequest` |
| Function | `snake_case`, verb-first | `parse_ingest`, `save_entry` |
| Error enum | `{Crate}Error` | `CoreError`, `DaemonError` |
| Result alias | `Result<T>` | `pub type Result<T> = std::result::Result<T, CoreError>` |
| Newtype | `PascalCase`, wraps in tuple | `EntryId(Uuid)`, `DeviceId(Uuid)` |
| Constants | `SCREAMING_SNAKE_CASE` | `METHOD_INGEST`, `DEFAULT_TTL_SECS` |
| JSON-RPC methods | `snake_case` | `ingest`, `confirm`, `tasks.list` |

## Error Handling Strategy

### Library crates

Use `thiserror`. Every variant carries context. No `.unwrap()` or `.expect()` except for truly impossible invariants (documented with `// SAFETY:`).

```rust
#[derive(Error, Debug)]
pub enum CoreError {
    #[error("parse error: {0}")]
    Parse(String),
    #[error("invalid verb: {0}")]
    InvalidVerb(String),
}
pub type Result<T> = std::result::Result<T, CoreError>;
```

### Binary crates

Use `anyhow` at the top level for ergonomics, but convert library errors explicitly:

```rust
fn main() -> anyhow::Result<()> {
    let entry = core::parse_ingest("...")
        .map_err(|e| anyhow::anyhow!("failed to parse: {e}"))?;
    // ...
}
```

### The `daemon` crate is both lib and bin

- `src/lib.rs` exports `error::DaemonError` (thiserror) for tests and other crates.
- `src/main.rs` uses `anyhow` and maps `DaemonError` at the boundary.

## Async Boundaries

| Layer | Async? | Rule |
|-------|--------|------|
| `proto` | No | Types only |
| `core` | No | Pure functions. `Clock` uses `AtomicU32` |
| `storage` | No | `rusqlite::Connection` is sync. Called from async via `spawn_blocking` if slow |
| `client` | Yes | `tokio::io::AsyncWriteExt`, `AsyncReadExt` |
| `daemon::server` | Yes | `tokio::net`, `tokio::signal` |
| `daemon::handler` | No | Receives deserialized structs, returns result. Sync fn called from async context |
| `daemon::storage` | No | Same as `storage` module |
| `cli::commands` | Yes | `tokio::main`, async client calls |
| `cli::tui` | Yes | `tokio::select!` on crossterm events + client notifications |

## Concurrency Model

- `core` is stateless. Multiple daemon tasks can call it in parallel with zero contention.
- `Clock` uses `AtomicU32` — lock-free and safe across threads.
- Shared mutable resources (`rusqlite::Connection`, subscription state, pending confirmations) live in `daemon`:
  - Phase 1: one connection at a time, sequential accept loop.
  - Phase 2+: one task per connection. `Storage` wrapped in `tokio::sync::Mutex` or dedicated writer task so SQLite writes never race.
- CPU-bound work (parsing, filtering, HLC generation) runs in parallel.
- I/O-bound work (SQLite, sockets) managed by `tokio` with explicit synchronization only where needed.

## Testing Strategy

### Unit tests

Live in the same file under `#[cfg(test)] mod tests`. Test the public API of the module.

```rust
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_simple_idea() {
        let entry = parse_ingest("hello", ...);
        assert_eq!(entry.kind, EntryKind::Idea);
        assert_eq!(entry.body, "hello");
    }
}
```

### Integration tests

Live in `tests/`. Use `common` module for setup helpers.

```rust
// tests/common/mod.rs
pub async fn spawn_test_daemon() -> TestHandle { ... }

// tests/ingest_e2e.rs
use common::spawn_test_daemon;
#[tokio::test]
async fn ingest_creates_row() { ... }
```

### Test data: builders, not fixtures

```rust
pub fn an_entry() -> EntryBuilder { ... }
let entry = an_entry().with_body("explore CRDTs").build();
```

## Plugin Model

- **Subprocesses** speaking JSON-RPC over stdio. Isolation, language-agnostic, hot-reload possible.
- **Manifest via `--manifest` flag:** daemon invokes plugin with `--manifest`, plugin prints JSON to stdout and exits. Manifest can never drift from the binary.
- **Core features** (creation, lifecycle, query, state, interactive flows) are built into the daemon, not plugins. Core is the product.
- **Plugins** are optional extensions: crypto, learning, news, ai-router, weather, etc.
- **Governance:**
  - Verb name uniqueness across all plugins (enforced)
  - API version check at load time (enforced)
  - Event topic namespacing and kind ownership are declared in the manifest but not yet enforced in code (Phase 6+)
- **One tier:** no distinction between "system" and "external" plugins. Bundled and user plugin directories use the same loader.

### Verb Taxonomy

| Category | Examples | Where |
|----------|----------|-------|
| Creation | `idea`, `task`, `note`, `capture` | Core |
| Lifecycle | `done`, `cancel`, `block`, `unblock` | Core |
| Universal mutation | `update`, `tag`, `delete` | Core |
| Query | `find`, `list` | Core |
| State | `focus`, `unfocus` | Core |
| Interactive flow | `triage`, `breakdown` | Core |
| Plugin-namespaced | `crypto price`, `learning topic` | Plugin |

**Ingest dispatcher priority:**

1. Plugin-owned verb → plugin handler
2. Core lifecycle verb → mutation handler
3. `kind` is Some (creation verb) → creation handler
4. Else → `ERR_PARSE "unknown verb"`

## Voice Input

- **External companion tool**, not part of the daemon. Daemon accepts text from any source.
- **Recommended:** Voxtype (Linux/macOS). Push-to-talk, fully local, multiple STT engines.
- **Route A — Direct:** Voxtype `post_process_command` pipes transcript to `braint ingest --source voice`. Daemon parses verb from first word. Fast, deterministic, offline.
- **Route B — LLM-routed:** Voxtype pipes transcript to MCP-aware CLI agent (opencode, claude-code). Agent sees daemon's tools via MCP and chooses which verb to call. Accepts loose phrasing. Requires LLM availability.
- **Voxtype profiles** map to keybinds. Example: `super+v` → Route A; `super+shift+v` → Route B.

## Subscription Model

- One-way push. No request ID — per JSON-RPC 2.0 notification spec.
- Two topics:
  - `Scratch` — `EntryChangeNotification` (full `Entry`) on every create/update/delete
  - `RecentActivity` — `ActivityNotification` (`seq`, `ts_ms`, `change`, `entry_id`, `kind`, `body_preview`) — survives entry deletion
- Internal sender: `mpsc::Sender<Vec<u8>>` (pre-serialized bytes). No re-serialization in hot path.
- Channel capacity: 1024. On `try_send` error, silently drop for that subscriber — slow clients miss events but never block.
- Connection cleanup: `SubscriptionManager::unregister_connection(connection_id)` removes all subs on disconnect.
- `DaemonState::commit_change` is the single call site: `record_activity` → `publish` → `publish_activity`. All handlers use this — never call `publish` directly.

## Event Bus (Phase 7+)

In-process pub/sub. Plugins publish on namespaced topics; subscribers receive; hooks fire on patterns.

**Causality metadata on every event:**

- `event_id` — UUIDv7
- `parent_event_id` — the event that caused this one
- `origin` — verb invocation or job that started the chain
- `chain_depth` — incremented per hop
- `chain_id` — same across all events in one causal chain

**Recursion guards:**

- Hard `chain_depth` cap (e.g., 5). Events beyond cap dropped with logged error.
- Per-chain idempotency: hook skips re-firing if same `chain_id` handled recently (60s window).

**Delivery:** at-most-once, fire-and-forget. Bounded channels; full channel = drop with warning. Critical paths (action log, sync log) get unbounded channels backed by SQLite.

## Established Patterns (from completed phases)

### TUI

- Layout: `topbar(1) | body(Min) | detail_strip(6) | footer(1)`
- Body split: left 60% | right 40%; right splits today 50% / activity 50%
- Left panel: tabbed entry list (`all` / `scratch` / `notes` / `ideas`) with `Tabs` widget
- Theme: `accent` = active border = statusbar background. No separate `border_active` field.
- Panels need both initial `list` RPC (snapshot) + subscription (live updates). Subscriptions alone are empty on startup.
- Search (`/`): client-side body/project substring filter
- Tag filter (`#`): client-side tag substring filter
- Global filter (`*`): filters all views simultaneously
- Detail overlay: `Enter` opens full-screen; `d/c/b` lifecycle; `D` delete confirm; `+` tag add; `-` tag remove; `K` cycle kind; `e` edit body

### Storage

- Tags stored as JSON `TEXT` columns (fast for per-entry reads). Query-by-tag may migrate to join table if needed.
- Activity log is append-only, separate from `entries` table. Never derive history from `entries` — deletes erase the source.
- `Storage::save/update/delete` + `Storage::record_activity` are separate calls. No transaction wrapping yet (acceptable at single-user scale; add when batch operations or sync arrive).

### Verb Grammar

- `VerbInvocation.positional: Vec<String>` carries unrecognized header tokens (e.g., `update <id> -- new body`)
- CRUD verbs: `view`, `update`, `delete`, `tag`, `untag`, `retype`
- Lifecycle verbs use `invocation.body` (first token) for entry ID. Don't migrate — it works and tests cover it.
- `PrincipalTag::Kind(String)` added for kind-change intent through existing verb grammar.
- Phase 5 renames `EntryKind::Todo` → `EntryKind::Task` and the `todo` verb → `task` (Voxtype pronounces "to do" as two words).

### Recurring Tasks (Phase 5+)

- A normal `task` entry carries a `recurring:` principal tag (e.g., `recurring:daily`, `recurring:weekly`, `recurring:weekdays`).
- A lightweight scheduler job scans for `recurring:*` tags and creates new `task` instances.
- Each instance is a real entry (trackable individually) linked back to its parent template.
- Schedule syntax: simple keywords for now (`daily`, `weekly`, `weekdays`). Cron-like syntax may be added later.
- **May migrate to a dedicated template table** if the tag-based approach becomes unwieldy.

### Category-Based Recurring (Phase 5+)

- User-defined category tags determine how recurring tasks behave: `wellness:`, `habit:`, `routine:`, etc.
- Categories are **not hardcoded** — the user invents them via tags.
- The system queries by category to decide when/how to surface: `wellness:` surfaces during focus with `scope:always`; `habit:` is tracked for streaks; `routine:` is time-of-day bound.
- A category is just a tag prefix that the scheduler and TUI know to query.

### Task Linking (Phase 5+)

- Any entry can link to any other entry via the `entry_links` table: `from_entry_id`, `to_entry_id`, `link_type`.
- `link_type` values: `relates_to`, `parent_of`, `child_of`, `blocks`, `blocked_by`.
- Works across all kinds (task ↔ idea, task ↔ note, task ↔ task).
- Referential integrity on delete (cascade or restrict — TBD during implementation).
- The TUI detail overlay shows linked entries. Focus view groups tasks with linked notes by project.

### Origin & External ID (Phase 6a+)

- Native entries: `origin:braint` (implicit — absent when created internally).
- External entries (Fizzy): `origin:fizzy` + `external_id:<fizzy_card_id>` + `source:<board_name>`.
- The `external_id:` prefix is namespaced per origin plugin (`fizzy:123`, `github:456`).
- Two-way sync uses `external_id` to map braint entries back to external system records.

### Voice

- Verb normalization strips `.,-_` from first token before matching.
- Voice commits directly (no pending) as of Phase 3. Pending map still exists for CLI `confirm`/`cancel` commands.
- `task` is the canonical creation verb (Voxtype transcribes "to do" as two words, not "todo").

### IPC

- Length-prefixed JSON framing: 4-byte big-endian length, then JSON bytes.
- Multiplexed client: background reader/writer tasks demux frames by `id` field to `oneshot::Sender`, notifications by `subscription_id` to `mpsc::Sender`.

## Performance Guidelines

1. **Borrow over clone.** Functions take `&str` until ownership is truly needed.
2. **No allocation in framing hot path.** `framing::read_frame` returns `Vec<u8>` because it must; parser works on `&str` without allocating.
3. **SQLite: prepare once, execute many.** `Storage` holds prepared statements for hot paths.
4. **TUI: no SQL queries on render.** Panels render from local state; updates from notifications.
5. **Streaming: bounded channels.** `tokio::sync::mpsc::channel(1024)` for most. Unbounded only for action log.

## Documentation Rules

- Every public type and function has a doc comment.
- Module-level docs (`//!`) explain the module's responsibility.
- `// SAFETY:` for every `unsafe` block (should be very few).
- `// TODO(phase-N):` for deferred work, with phase number.
- `// NOTE:` for non-obvious invariants.
- No `.unwrap()` or `.expect()` in library code except for truly impossible invariants.

## Pre-Merge Checklist

Before opening a PR or marking a phase complete, run the same checks CI runs:

```bash
cargo build --workspace
cargo test --workspace
cargo clippy --workspace -- -D warnings
cargo fmt -- --check
```

CI runs on Ubuntu and macOS. If you only develop on one OS, trust that cross-platform issues (path handling, signal semantics, process groups) will be caught on the other.

## Versioning & Evolution

- These conventions apply from Phase 1 onward.
- When a new pattern is needed, propose it here first, then implement.
- Breaking a convention allowed if reason documented in `// NOTE:` or brief ADR in `docs/adr/`.
