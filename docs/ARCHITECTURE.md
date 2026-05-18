# Architecture Conventions — braint

> Rules for how code is organized inside every crate. Read this before writing code in any phase. Update it when a new pattern is established.

---

## Guiding Principles

1. **A module is a unit of cohesion.** One file = one responsibility. If you describe a module with "and," split it.
2. **Dependency direction is strict.** Inner layers (core, storage) do not know about outer layers (server, CLI, TUI). The `daemon` crate is the adapter layer; it owns the async runtime and wires pure logic to I/O.
3. **Errors are structured and typed.** Every crate defines its own error enum with `thiserror`. `anyhow` is for binaries and top-level glue only — never for library crates.
4. **Pure logic is sync and testable without tokio.** If a function needs `async`, question whether it should be in `core`.
5. **Performance is by design, not by optimization.** Zero-copy where natural (borrowing), explicit cloning where needed, no premature abstraction.
6. **Public API is minimal.** Re-export only what callers need. Internal modules stay `pub(crate)`.

---

## Crate-Level Layout

### Every crate follows this directory convention

```
crates/braint-{name}/
├── Cargo.toml
├── src/
│   ├── lib.rs          # Minimal: re-exports, feature flags, doc root
│   ├── error.rs        # ONE error enum for the whole crate (thiserror)
│   ├── {domain}/       # One directory per major concern
│   │   ├── mod.rs
│   │   ├── ...
│   └── {domain}/
│       ├── mod.rs
│       └── ...
└── tests/
    ├── common/
    │   └── mod.rs      # Shared test helpers (setup, builders, fixtures)
    └── {feature}_test.rs
```

Rules:
- `lib.rs` is a table of contents, not a junk drawer. No logic, no long functions.
- `error.rs` lives at crate root. All submodules return `crate::error::Error` or `Result<T, crate::error::Error>`.
- Integration tests live in `tests/`, not inside `src/`.
- Unit tests live in the same file as the code they test (`#[cfg(test)] mod tests`).

---

## Crate-by-Crate Architecture

### `braint-proto` — The contract layer

**Responsibility:** Everything that crosses a crate boundary. Types, wire format, method names. No logic, no I/O.

```
src/
├── lib.rs              # Re-export all submodules; version constant
├── entry.rs            # Entry, EntryId, EntryKind, HLC, DeviceId, Source, TagSet
├── jsonrpc.rs          # JsonRpcRequest, JsonRpcResponse, JsonRpcError
└── method.rs           # Method name constants (METHOD_INGEST, etc.)
                     # + request/response types per method (IngestRequest, IngestResponse)
```

**Rules:**
- All types derive `Serialize + Deserialize`.
- Newtypes over primitive types (`EntryId(Uuid)`, `DeviceId(Uuid)`) prevent accidental mixing.
- No `async`, no `tokio`, no `std::fs`, no `rusqlite`.

---

### `braint-core` — The domain layer

**Responsibility:** Pure business logic. Parsing, validation, query building, filtering. No SQLite, no sockets, no `tokio`.

```
src/
├── lib.rs              # Re-export submodules
├── error.rs            # CoreError (ParseError, ValidationError, ...)
├── parse.rs            # Text → Entry (parse_ingest, parse_verb, ...)
├── clock.rs            # HLC generation, device ID handling
├── filter.rs           # focus_filter, query builders (Phase 6+)
└── view.rs             # Read-only views over Entry (Task view, etc. Phase 4b+)
```

**Rules:**
- Every public function is a pure function (output depends only on inputs) or a method on a small struct with explicit state (`Clock`).
- `core` returns `crate::error::Result<T>` (alias for `std::result::Result<T, CoreError>`).
- `Clock` is the only mutable state in `core`. It uses `AtomicU32`, not `Mutex`.
- No `String` allocations in hot paths if `&str` suffices. Parser works on `&str` slices.

---

### `braint-client` — The IPC client layer

**Responsibility:** Connect to daemon, send requests, receive responses. Framing, connection lifecycle. No CLI logic, no TUI rendering.

```
src/
├── lib.rs              # Re-export Client, framing
├── error.rs            # ClientError (Io, Serde, DaemonUnreachable, ...)
├── framing.rs          # Length-prefixed JSON (write_frame, read_frame)
└── client.rs           # Client struct: connect, send_request, close
```

**Rules:**
- `Client` owns the `LocalSocketStream`. Drop = close.
- `send` is generic over request/response types, bounded by `Serialize`/`DeserializeOwned`.
- Connection errors are mapped to `ClientError::DaemonUnreachable` with a helpful message.
- No `anyhow`. Structured errors so CLI can choose exit codes.

---

### `braint-daemon` — The adapter / runtime layer

**Responsibility:** Owns the async runtime, the socket, the SQLite connection, and the wiring between them. Business logic delegates to `core`; persistence delegates to `storage`.

```
src/
├── lib.rs              # Re-export public API for tests
├── main.rs             # Minimal: init tracing, build deps, call daemon::run()
├── error.rs            # DaemonError (Storage, Io, JsonRpc, ...)
├── config.rs           # DaemonConfig, socket path, db path (Phase 2+)
├── server/
│   ├── mod.rs          # run(listener, state) → accept loop
│   ├── connection.rs   # One connection: read frame → dispatch → write frame
│   └── state.rs        # Shared daemon state: Arc<RwLock<...>> or channels
├── handler/
│   ├── mod.rs          # Dispatch table: method name → handler fn
│   ├── ingest.rs       # handle_ingest: core::parse + storage::save
│   └── confirm.rs      # handle_confirm, handle_cancel (Phase 2)
├── storage/
│   ├── mod.rs          # Storage struct, public API (entries + activity log)
│   ├── connection.rs   # Connection management, WAL, pragmas
│   ├── migrations/
│   │   ├── mod.rs      # Migration runner (table-driven, idempotent)
│   │   ├── 0001_*.sql  # entries table
│   │   ├── 0002_*.sql  # tags columns
│   │   └── 0003_*.sql  # activity log table (Phase 4f)
│   ├── entry.rs        # Entry CRUD: save, get, list, update
│   └── query.rs        # Query builders, filter application (Phase 4+)
└── plugin/
    ├── mod.rs          # Plugin manager (Phase 4a)
    ├── lifecycle.rs    # Spawn, crash detection, restart (Phase 4a)
    └── router.rs       # Verb routing to plugins (Phase 4a)
```

**Rules:**
- `main.rs` is < 50 lines. It builds `DaemonConfig`, opens `Storage`, creates `Handler`, and calls `server::run`.
- `server::connection` is the ONLY place that knows about length-prefixed framing. Handler functions receive deserialized request structs.
- `handler::mod.rs` is a pure dispatch table. No business logic — just "call this handler with these args."
- `storage` is the ONLY place that knows about `rusqlite`. No SQL outside `storage/`.
- Shared state (for Phase 2+ subscriptions, pending confirmations) lives in `server::state` and is `Arc<tokio::sync::RwLock<…>>` or `tokio::sync::mpsc` channels. Never `std::sync::Mutex` in async code.
- Every write to storage goes through a single path so WAL mode assumptions hold.

---

### `braint-cli` — The user-facing binary

**Responsibility:** Parse CLI args, invoke client, print output, launch TUI. No socket logic directly — delegates to `client`.

```
src/
├── main.rs             # Arg parsing, dispatch to command handlers, TUI gate
├── error.rs            # CliError (Daemon, Io, ...)
├── args.rs             # Clap derive structs (Cli, Command, IngestArgs, ...)
├── commands/
│   ├── mod.rs          # dispatch(cmd) → Result<()>
│   ├── ingest.rs       # ingest command handler
│   ├── confirm.rs      # confirm/cancel (Phase 2)
│   └── list.rs         # list tasks, notes, etc. (Phase 4+)
├── output.rs           # Human formatter vs NDJSON formatter
└── tui/
    ├── mod.rs          # TUI bootstrap, panic hook, event loop
    ├── app.rs          # App state: panels, focus, mode
    ├── panels/         # One file per panel
    │   ├── scratch.rs
    │   ├── today.rs
    │   └── search.rs
    └── widgets/        # Reusable ratatui components
        └── header.rs
```

**Rules:**
- `main.rs` decides "CLI mode or TUI mode?" then delegates. No logic after the branch.
- `commands/` handlers return `Result<()>` and print via `output.rs`.
- `output.rs` owns the `--json` flag. All command handlers return data; `output.rs` decides how to render it.
- TUI is a separate module tree. It uses `client` to talk to the daemon, same as CLI commands.
- TUI cleanup is bulletproof: `panic_hook` restores terminal on panic; `Drop` impl on `App` cleans up on normal exit.

---

### `braint-plugin-sdk` — The plugin author layer

**Responsibility:** Everything a plugin author needs. Subprocess plumbing, manifest generation, attribute macros.

```
src/
├── lib.rs              # Re-export all public symbols
├── error.rs            # PluginSdkError
├── transport.rs        # JSON-RPC over stdio framing (same as client framing)
├── manifest.rs         # PluginManifest type, manifest generation helpers
├── router.rs           # Route incoming JSON-RPC to user-defined handlers
└── macro.rs            # #[verb], #[on_event] proc-macro stubs (Phase 4a)
```

**Rules:**
- Shares framing logic with `client` (copy the code, don't depend on `client` — plugins shouldn't depend on client crate).
- Manifest is generated at compile time from attribute macros.
- `--manifest` flag handling is built-in: if argv contains `--manifest`, print manifest and exit before user code runs.

---

## Error Handling Strategy

### Library crates (`proto`, `core`, `client`, `plugin-sdk`, `daemon` as lib)

Use `thiserror`:

```rust
// crates/braint-core/src/error.rs
use thiserror::Error;

#[derive(Error, Debug)]
pub enum CoreError {
    #[error("parse error: {0}")]
    Parse(String),
    #[error("invalid verb: {0}")]
    InvalidVerb(String),
}

pub type Result<T> = std::result::Result<T, CoreError>;
```

- Every error variant carries context.
- No `.unwrap()` or `.expect()` in library code except for truly impossible invariants (documented with `// SAFETY:`).

### Binary crates (`daemon` bin, `cli` bin)

Use `anyhow` at the top level for ergonomics, but convert library errors explicitly:

```rust
fn main() -> anyhow::Result<()> {
    let entry = core::parse_ingest("...").map_err(|e| anyhow::anyhow!("failed to parse: {e}"))?;
    // ...
}
```

### The `daemon` crate is both lib and bin

- `src/lib.rs` exports `error::DaemonError` (thiserror) for tests and other crates.
- `src/main.rs` uses `anyhow` and maps `DaemonError` at the boundary.

---

## Async Boundaries

| Layer | Async? | Rule |
|-------|--------|------|
| `proto` | No | Types only. |
| `core` | No | Pure functions. `Clock` uses `AtomicU32`, not async locks. |
| `storage` | No | `rusqlite::Connection` is sync. Called from async tasks via `tokio::task::spawn_blocking` if the query is slow (Phase 4+). Phase 1: direct call is fine. |
| `client` | Yes | `tokio::io::AsyncWriteExt`, `AsyncReadExt`. |
| `daemon::server` | Yes | `tokio::net`, `tokio::signal`. |
| `daemon::handler` | No | Receives deserialized structs, returns result. Called from async context but is sync itself. |
| `daemon::storage` | No | Same as `storage` module. |
| `cli::commands` | Yes | `tokio::main`, async client calls. |
| `cli::tui` | Yes | `tokio::select!` on crossterm events + client notifications. |

---

## Concurrency Model

`core` is stateless. Functions like `parse_ingest` take inputs and return new values — no shared mutable state, no locks needed. Multiple daemon tasks can call `core` in parallel with zero contention.

`Clock` is the only mutable struct in `core`. It uses `AtomicU32`, so `clock.now()` is lock-free and safe across threads.

Shared mutable resources (`rusqlite::Connection`, subscription state, pending confirmations) live in `daemon`, not `core`. `daemon` serializes access to them:

- **Phase 1:** One connection at a time, sequential accept loop — no contention.
- **Phase 2+:** One task per connection. `Storage` is wrapped in `tokio::sync::Mutex` or moved to a dedicated writer task so SQLite writes never race.

CPU-bound work (parsing, filtering, HLC generation) runs in parallel. I/O-bound work (SQLite, sockets) is managed by `tokio` with explicit synchronization only where needed.

---

## Testing Strategy

### Unit tests

Live in the same file, under `#[cfg(test)] mod tests`. Test the public API of the module.

```rust
// crates/braint-core/src/parse.rs
pub fn parse_ingest(text: &str, ...) -> Entry { ... }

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

Live in `tests/`. Use the `common` module for setup helpers.

```rust
// crates/braint-daemon/tests/common/mod.rs
pub async fn spawn_test_daemon() -> TestHandle { ... }

// crates/braint-daemon/tests/ingest_e2e.rs
use common::spawn_test_daemon;

#[tokio::test]
async fn ingest_creates_row() {
    let handle = spawn_test_daemon().await;
    // ...
}
```

### Test data: builders, not fixtures

Prefer builder functions over static JSON files:

```rust
// tests/common/builders.rs
pub fn an_entry() -> EntryBuilder { ... }

// In test:
let entry = an_entry().with_body("explore CRDTs").build();
```

---

## Naming Conventions

| Thing | Rule | Example |
|-------|------|---------|
| Crate | `braint-{name}` | `braint-daemon`, `braint-cli` |
| Binary | `braintd` (daemon), `braint` (cli) | — |
| Module file | `snake_case.rs` | `entry.rs`, `jsonrpc.rs` |
| Struct | `PascalCase` | `JsonRpcRequest`, `HybridLogicalClock` |
| Function | `snake_case`, verb-first | `parse_ingest`, `save_entry`, `handle_confirm` |
| Error enum | `{Crate}Error` | `CoreError`, `DaemonError` |
| Result alias | `Result<T>` | `pub type Result<T> = std::result::Result<T, CoreError>;` |
| Newtype | `PascalCase`, wraps in tuple | `EntryId(Uuid)`, `DeviceId(Uuid)` |
| Constants | `SCREAMING_SNAKE_CASE` | `METHOD_INGEST`, `DEFAULT_TTL_SECS` |
| JSON-RPC methods | `snake_case` | `ingest`, `confirm`, `tasks.list` |

---

## Performance Guidelines

1. **Borrow over clone.** Functions take `&str` until ownership is truly needed. `Entry::body` is `String` because it must own; but `parse_ingest` takes `&str`.
2. **No allocation in framing.** `framing::read_frame` returns `Vec<u8>` because it must; but the parser should work on `&str` without allocating.
3. **SQLite: prepare once, execute many.** `Storage` holds prepared statements for hot paths (Phase 4+).
4. **TUI: no SQL queries on render.** Panels render from local state. Updates come from notifications.
5. **Streaming: bounded channels.** `tokio::sync::mpsc::channel(1024)` for most. Unbounded only for the action log.

---

## Documentation Rules

- Every public type and function has a doc comment.
- Module-level docs (`//!`) explain the module's responsibility.
- `// SAFETY:` for every `unsafe` block (there should be very few).
- `// TODO(phase-N):` for deferred work, with the phase number.
- `// NOTE:` for non-obvious invariants that future readers need.

---

## Lessons from Phase 1

Real gotchas that surfaced during implementation. Update this as new phases teach new things.

### `interprocess` tokio API

- Import from `interprocess::local_socket::tokio::prelude::*`, not direct module paths.
- `LocalSocketStream::connect` takes a `Name` from `path.to_fs_name::<GenericFilePath>()`, not a raw `&str`.
- `LocalSocketListener::accept()` returns just a `Stream` (not a tuple).
- Creating a listener requires the `ListenerOptions` builder: `ListenerOptions::new().name(name).create_tokio()`.

### `rusqlite` parameter binding

- The `params!` macro creates temporary values. Returning `impl Params` from a function fails because the temporaries are dropped before the caller uses them.
- **Fix:** Return a fixed-size array `[rusqlite::types::Value; N]` instead. It owns its data and implements `Params`.

### Workspace dependency hygiene

- Every crate that uses a proc-macro crate (e.g., `thiserror`) must declare it as a **direct** dependency. Transitive deps do not enable derive macros.
- `tracing-subscriber` needs `features = ["env-filter"]` explicitly; it is not on by default.

### Lifetime gotchas with `to_string_lossy()`

- `path.to_string_lossy()` returns a `Cow<str>` that borrows from `path`. Calling `.to_fs_name()` on it fails because the `Cow` is temporary.
- **Fix:** `let s = path.to_string_lossy().to_string();` then `s.to_fs_name::<GenericFilePath>()`.

### UDS path limits

- Linux/macOS UDS paths are limited to ~104–108 bytes. `tempfile::tempdir()` paths can be long.
- **Fix:** Use short prefixes (`tempfile::Builder::new().prefix("b")`) and short socket names (`s.sock`).

### `thiserror` derive requires direct dep

- `#[derive(Error)]` and `#[from]` only work if the crate using them directly depends on `thiserror`. A transitive dep through another workspace crate is not enough.

### Lessons from Phase 2

Real gotchas and decisions from Phase 2 implementation.

#### Multiplexed JSON-RPC client
The `braint-client` `Client` now maintains background reader and writer tasks that demux frames:
- Frames with `"id"` field → matched to pending `oneshot::Sender` by request ID
- Frames without `"id"` (notifications) → routed by `params.subscription_id` to the subscription's `mpsc::Sender`
This pattern enables subscriptions and regular RPCs to share a single connection. Copying the approach when adding new streaming features.

#### `EntryFilter` implemented as inherent method, not trait impl
Orphan rules prevent implementing a method on `EntryFilter` (from `braint-proto`) inside `braint-daemon`. The filter evaluation lives in `daemon::subscription::filter` as a standalone function `filter_matches(&EntryFilter, &Entry) -> bool`, not as `EntryFilter::matches`.

#### `ratatui 0.30` API notes
- `Frame` is not generic — `render(f: &mut Frame)`, not `render<B: Backend>(f: &mut Frame<B>)`.
- `terminal.draw()` returns `Result<CompletedFrame, B::Error>` where `B::Error` is not `std::io::Error` — map via `.to_string()`.
- `TestBackend::buffer()` returns `&Buffer`; index cells with `buffer[(x, y)]`.
- `EventStream` requires `crossterm` feature `event-stream`.

#### `[lib]` target needed for integration tests
`braint-cli` is a binary crate. To write `crates/braint-cli/tests/` integration tests that `use braint_cli::tui::App`, the crate needs a `[lib]` target in `Cargo.toml` (pointing at `src/lib.rs`) alongside the `[[bin]]` target. Without it, `rustc` can't build the library form that tests import.

#### Storage tags as JSON TEXT
Principal and free tags are stored as JSON `TEXT` columns (not separate rows). This was the fastest path for Phase 2 where only per-entry reads are needed. Phase 4+ query-by-tag will use `json_each()` or a proper join table if performance requires. Do not change this prematurely.

#### `DaemonState` is `Clone` via Arc
`DaemonState` derives nothing — it's manually `Clone` because all fields are `Arc<…>`. `clone()` is cheap (just increments refcounts). Each connection task receives `state.clone()` in its `tokio::spawn` closure.

#### Voice confirmation TTL handling
`PendingMap::take()` returns `None` for both "not found" and "expired". The `contains()` check distinguishes these cases: present-but-expired → `ERR_TTL_EXPIRED`; absent → `ERR_NOT_FOUND`. The sweeper task is intentionally omitted in Phase 2 (memory leak is negligible for <60s entries at single-user load). Add the sweeper task in Phase 4a when plugin jobs can generate high volume.

#### `idea` vs `capture` — same now, different later
Both verbs land in scratch and look identical in Phase 2. The distinction is intentional for Phase 4b:

- **`idea`** (`EntryKind::Idea`) — explicit user intent. The user consciously said "this is an idea." Always a direct CLI/TUI action.
- **`capture`** (`EntryKind::Capture`) — the generic ingest verb used by the **capture system plugin**. Voice wrappers (`voxtype-to-daemon.sh`), eww widgets, piped stdin — all external sources funnel through `capture` so the plugin can route them to scratch or directly to a project based on context. The plugin owns the routing logic; `capture` is its entry point.

In Phase 2 (no capture plugin yet), both route identically to scratch. Do not collapse them into one `EntryKind` — the type distinction drives plugin routing in Phase 4b. If you add a filter for "show only ideas" vs "show all captures from external sources," `EntryKind` is what you filter on.

#### TUI: two overlapping subscriptions cause duplicate activity entries
**What happened:** The first TUI implementation used two subscriptions — one for Scratch (all entries), one for Recent Activity (all entries since startup). When a new entry was created, both subscriptions fired. The Scratch handler already pushed to the activity panel, then the Activity subscription fired and pushed again → every new entry appeared twice in Recent Activity.

**Root cause:** Both filters matched identical entries. With two subs, every new entry triggers two separate notification deliveries to the same client, and both code paths wrote to `ActivityPanel`.

**Fix:** Use a single subscription (`EntryFilter::default()`). One notification per entry, one handler, updates both panels exactly once. Never subscribe to two overlapping filters and write to the same panel from both handlers.

**Rule:** If two subscriptions would match the same entry, merge them into one. Keep the filter as the source of truth for what a panel shows; do the panel-routing logic client-side in a single handler.

#### TUI: subscription-only feeds are empty on startup
**What happened:** TUI panels showed nothing until a new entry was captured, even when the database had hundreds of existing entries. Subscriptions are live-push only — the daemon never replays history to a new subscriber.

**Root cause:** Subscriptions fire on `Created`/`Updated`/`Deleted` events going forward. There is no "send me all matching entries that already exist" semantic in the subscription protocol. The TUI had no initial load.

**Fix:** On TUI startup, call the `list` RPC before the event loop to pre-populate panels:
- Scratch panel: `list` with `EntryFilter::default()`, limit 200, reverse order so newest is at top.
- Activity panel: `list` with `since_ms = today_midnight_utc()`, limit 200, same order trick.
After the initial load, subscriptions keep both panels live for new events.

**Rule:** Every TUI panel that shows historical data needs both an initial `list` call (snapshot) and a subscription (live updates). Subscriptions alone only work for "show me what happens next" panels like a notification feed.

#### Activity panel: `list` entries ≠ activity history
**What happened:** The initial Activity panel workaround called `list entries since today_start_ms` and displayed them as dim "·" rows. This was misleading — it showed current state, not history. Deleted entries were invisible, and all entries appeared as "existing" rather than "created/updated/deleted."

**Root cause:** The `entries` table is current state. A deleted entry leaves no trace in it. You cannot reconstruct history from current state.

**Fix (Phase 4f):** A separate `activity` table — append-only, no FK to `entries`, survives deletions. Every `commit_change` path writes an activity row before broadcasting the subscription notification. The TUI calls `list_activity` (not `list entries`) for the initial load.

**Rule:** Entry state and entry history are separate concerns. Never derive history from the `entries` table — deletes erase the source. Always use the `activity` table for audit/feed purposes.

#### `SubscriptionTopic::RecentActivity` was a stub for two phases
The `RecentActivity` variant has existed in the `SubscriptionTopic` enum since Phase 2. However, `SubscriptionManager::publish` never branched on it — it only checked `EntryFilter` match, so all topics were treated identically. Phase 4f wires `publish_activity` to actually emit `ActivityNotification` frames to `RecentActivity` subscribers. If you add a new `SubscriptionTopic` variant, verify it is actually routed in `subscription/mod.rs` before relying on it in client code.

### Lessons from Phase 4e/4f

Real gotchas and decisions from Phase 4e (TUI redesign) and Phase 4f (persistent activity log).

#### TUI layout: 4-zone vertical split

The inspector layout uses a fixed vertical split: `topbar(1) | body(Min(0)) | detail_strip(6) | footer(1)`. The body splits into `left 60% | right 40%`; the right half splits `today 50% / activity 50%`. Detail strip was increased from 4 to 6 rows when `Borders::ALL` replaced `Borders::TOP` — inner area stayed 4 lines. If you add content lines to the strip, increase the constraint first.

#### Theme: active border = accent, no separate `border_active` field

The `Theme` struct has no `border_active` field. Focused panels use `theme.accent` directly as their border color — same as the brand color. `theme.border_dim` is for unfocused panels only. The footer statusbar also uses `accent` as background color. Don't add a separate field for "highlighted" borders; use `accent` consistently.

#### Subscription `NotifySender` changed to pre-serialised bytes

Originally `NotifySender = mpsc::Sender<JsonRpcNotification<EntryChangeNotification>>`. After adding `ActivityNotification` as a second notification type (Phase 4f), the type was changed to `mpsc::Sender<Vec<u8>>` (pre-serialised). This avoids a generic channel type that would need to carry an enum. The forwarding task in `handler::subscribe` no longer calls `serde_json::to_vec` — the publisher does it. If you add a third notification type, the same channel works: just serialise before `try_send`.

#### `project:` in the `tag` verb was not applied

`handle_tag` in `handler/crud.rs` only applied `invocation.tags.principal` and `invocation.tags.free`. The `invocation.project` field was silently ignored — so `tag <id> project:rails` would succeed (200 OK) but leave the entry's project field unchanged. Fix: explicitly copy `invocation.project` onto the entry when present. Always check `VerbInvocation` fields you intend to use — unused fields fail silently.

Corollary: the TUI `normalize_tag_input` must also recognise `project:` as a known prefix or it prepends `#` (turning `project:rails` into `#project:rails` before the verb even parses it). Keep `KNOWN_TAG_PREFIXES` in sync with what the core parser handles.

#### Activity panel ordering: newest-first insertion vs. append

`list_activity` returns rows `ORDER BY seq DESC` (newest at index 0). The TUI initial load iterates in reverse so oldest entries append first → newest lands at the visual top, consistent with live events that `insert(0)`. If you change the query order, also invert the iteration direction in `event_loop.rs`.

#### `:q` not `q` for quit

The TUI quit action was changed from bare `q` to `:q` / `:quit` (vim command mode). `q` is now a no-op in normal mode. Rationale: `q` was too easy to hit accidentally while typing in any text field that falls through to normal mode. Command mode (`:`) provides a clear intentional barrier. Any future "safe quit" / "quit with unsaved" logic should also live in `run_command`.

### Lessons from Phase 3

Real gotchas from Phase 3 (Voxtype voice integration).

#### Voxtype runs as a systemd user service
`voxtype daemon` runs via `systemctl --user`. Config is read by the daemon process, not the CLI. Changes to `~/.config/voxtype/config.toml` require `systemctl --user restart voxtype` to take effect.

#### `post_process_command` requires an absolute path
The daemon's PATH is minimal (no `~/.local/bin`, no `~/.cargo/bin`). Always use the full path in the config:
```toml
[profiles.braintd]
post_process_command = "/home/matt/.local/bin/voxtype-to-braint.sh"
```
Scripts that call other user binaries must export PATH themselves:
```bash
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"
```

#### `voxtype config` does not display profiles
The `voxtype config` command shows only the global config. Profiles are not listed even when correctly defined. Verify profiles by reading the systemd service logs:
```bash
journalctl --user -u voxtype -f
```
A successful profile activation logs: `INFO Using profile override: <name>`.

#### `post_process_command` receives transcript via stdin, stdout becomes output text
If stdout is empty, voxtype falls back to the original transcript (typed or clipboard depending on `output_mode`). Use `output_mode = "clipboard"` in the profile to avoid typing the fallback text into the focused window.

#### Voice ingest commits directly (no pending) in Phase 3
`IngestResponse::Committed` now carries `kind: EntryKind` and `body: String` so the CLI can show an informational notification without a round-trip. The pending map still exists for `confirm`/`cancel` CLI commands but the daemon no longer routes voice through it. Re-evaluate pending flow in Phase 4+ if needed.

#### Verb normalization needed for voice input
Voice transcription often attaches punctuation to the first word ("idea." or "todo,"). The parser now strips `.,-_` from the first token before verb matching. This must happen before the `match` — not as a post-match fixup.

---

## Subscription Model

Subscriptions are one-way push. No request ID — per JSON-RPC 2.0 notification spec.

Two subscription topics exist with distinct notification types:

| Topic | Method constant | Notification type | When emitted |
|-------|----------------|-------------------|--------------|
| `Scratch` | `METHOD_NOTIFY_ENTRY_CHANGED` | `EntryChangeNotification` (carries full `Entry`) | Every entry create/update/delete |
| `RecentActivity` | `METHOD_NOTIFY_ACTIVITY` | `ActivityNotification` (carries `seq`, `ts_ms`, `change`, `entry_id`, `kind`, `body_preview`) | Same events, but routed separately; survives entry deletion |

`SubscriptionEntry` stores the `topic` field. `publish` routes only to `Scratch` subs; `publish_activity` routes only to `RecentActivity` subs. They never cross-deliver.

Internal sender type is `mpsc::Sender<Vec<u8>>` (pre-serialised bytes). The forwarding task in `handler::subscribe` just moves bytes to the connection writer — no re-serialisation in the hot path.

Channel capacity is 1024. On `try_send` error (full channel), the notification is silently dropped for that subscriber — slow clients miss events but never block the daemon.

Connection cleanup: `SubscriptionManager::unregister_connection(connection_id)` removes all subscriptions for the connection on disconnect.

`DaemonState::commit_change` is the single call site that combines: `Storage::record_activity` → `subs.publish` → `subs.publish_activity`. All handler paths (ingest, confirm, mutate, crud) use this helper — never call `subs.publish` directly.

---

## Technical Debt Register

Debt items discovered during implementation, scheduled for cleanup. Update phase numbers when they land.

| # | Debt | Phase to fix | Reason | Current workaround |
|---|------|-------------|--------|-------------------|
| 1 | **Framing refactor** | ~~2 or 4a~~ deferred to Phase 4a (confirmed) | Manual `read_frame`/`write_frame` is 20 lines but lacks buffering, backpressure, and stream combinators. `tokio-util::codec::LengthDelimitedCodec` or `rmcp`'s stdio transport (for plugin IPC) may replace it. | Manual framing works fine for one request/response. |
| 2 | **Eliminate `unwrap`/`expect`** | ~~2~~ resolved in Phase 2 | Production code has `unwrap()` in `main.rs` (temp dir) and test helpers. Phase 2 adds config loading, verb parsing, and confirmation flows — all new failure modes that need proper handling. | Config loading and handlers now use proper error types. |
| 3 | **Structured error taxonomy** | ~~2~~ resolved in Phase 2 | Daemon errors are generic strings. CLI can't distinguish "disk full" from "bad parse." Need JSON-RPC error code ranges mapped to daemon error variants. | `error_codes.rs` added canonical constants; CLI output mode handles structured output. |
| 4 | **Socket graceful shutdown** | ~~2~~ resolved in Phase 2 | Daemon deletes stale socket on startup but doesn't catch `SIGTERM`/`SIGINT` to clean up on exit. | `ctrl_c` handler added in `server::run`. |
| 5 | **Connection concurrency** | ~~2~~ resolved in Phase 2 | Phase 1 handles one connection at a time. Phase 2 TUI + CLI simultaneous use requires per-connection tasks + `Arc<Mutex<Storage>>`. | Per-connection tasks + `Arc<Mutex<Storage>>` implemented. |
| 6 | **No transaction wrapping entry + activity writes** | Phase 5+ | `Storage::save/update/delete` and `Storage::record_activity` are separate `conn.execute` calls. A crash between them leaves the entry committed but activity row missing. | Acceptable at single-user scale; add `conn.transaction()` when introducing batch operations or sync. |

---

## Versioning & Evolution

- These conventions apply from Phase 1 onward.
- When a new pattern is needed (e.g., a new crate, a new layer), propose it here first, then implement.
- Breaking a convention is allowed if the reason is documented in a `// NOTE:` or a brief ADR in `docs/adr/`.
