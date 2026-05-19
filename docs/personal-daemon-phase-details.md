# Personal Daemon — Phase Details

A companion to the build plan. For each phase: pre-flight checks, step-by-step work order, architecture notes, gotchas, tips, and definition of done. No code — just the *how* underneath the *what* in the build plan.

Read the phase before starting it. Reference it while working. Update it if you learn something the future-you would want to know.

---

## Phase 0 — Workspace skeleton

**Pre-flight check**
- Rust toolchain installed (`rustup`, stable channel pinned in `rust-toolchain.toml` for reproducibility).
- Project name chosen. This locks crate prefixes, socket names, config paths, repo name.
- GitHub repo created (private or public, your call).
- Decided on license: MIT/Apache-2.0 dual is the Rust standard.

**Steps in order**
1. `cargo new --bin <name>` at the repo root, then convert to a workspace: delete the auto-generated `src/`, replace `Cargo.toml` with a workspace manifest.
2. Create the empty crates: `cargo new --lib crates/proto`, `--lib crates/core`, `--lib crates/client`, `--lib crates/plugin-sdk`, `--bin crates/daemon`, `--bin crates/cli`. (Storage starts as a module inside `daemon` — promote to its own crate later if it earns it. Skip `xtask` for now — a `justfile` covers the simple cases without an extra crate.)
3. Populate the workspace `Cargo.toml`: list members, declare `[workspace.dependencies]` with pinned versions of the shared crates.
4. Add `rust-toolchain.toml` pinning the Rust version.
5. Add `.gitignore` (target/, .env, .DS_Store).
6. Add `rustfmt.toml` and `clippy.toml` with project conventions (e.g. `edition = "2021"`, max width 100).
7. Add `.github/workflows/ci.yml` running `cargo build`, `cargo test`, `cargo clippy -- -D warnings`, `cargo fmt --check` on Linux and macOS matrices.
8. Add minimal `README.md` with a one-paragraph elevator pitch and a "status: pre-alpha" banner.
9. Verify `cargo build` succeeds from a clean clone. Push.

**Architecture notes**
- Workspace dependencies in `[workspace.dependencies]` mean each member crate references the version with `dep.workspace = true`. One place to bump versions.
- Use a `justfile` for common command shortcuts (`just dev`, `just check`, `just release`). Simple, requires only the `just` tool, no extra crate. Migrate to an `xtask` binary later *only* if you find yourself wanting to share code between the workspace and your build automation (cross-platform packaging, regenerating files from workspace types, etc.).
- Keep the crate graph acyclic: `proto` depends on nothing, `core` depends on `proto`, `daemon` depends on `proto`/`core` (and contains the storage module), `cli` depends on `proto`/`client`/`core`, `client` depends on `proto`, `plugin-sdk` depends on `proto`/`core`. Don't let anything reach upward.

**Gotchas**
- Don't put `tokio` in `core`. The temptation is real because you'll want async APIs everywhere. Resist. `core` stays sync and pure; `daemon` adapts it to async.
- Setting up CI for macOS now (even with one test) catches platform-specific issues before they pile up.
- Don't commit `Cargo.lock` to `.gitignore`. For a binary project (which this is), commit the lock file — reproducible builds matter.

**Tips**
- Use `cargo-nextest` for test runs; faster and clearer output than `cargo test`.
- Set `panic = "abort"` in release profile to shrink the binary. Set `lto = "thin"` and `codegen-units = 1` for the smallest, fastest release builds.
- A `justfile` for common invocations: `just dev` runs the daemon with debug logs, `just check` runs fmt + clippy + test, `just demo <phase>` runs the smoke test for a phase.

**Definition of done**
- `cargo build` succeeds. `cargo test` passes (zero tests is fine). CI is green on Linux + macOS. Repo has README, license, .gitignore, toolchain file, format/lint configs.

---

## Phase 1 — Skeleton end-to-end

**Pre-flight check**
- Phase 0 complete.
- Decided: the local socket path convention (use `directories` crate's `runtime_dir()` on Linux/macOS; fall back to a temp path; named pipe on Windows).

**Steps in order**
1. **`proto` first.** Define the core wire types: `EntryId` (UUIDv7 wrapper), `Entry`, `EntryKind` (just `Idea` for now), `HybridLogicalClock`, `DeviceId`. All `serde`-derived. Constants for JSON-RPC method names.
2. **Define the first JSON-RPC method**: `ingest`. Request: `{ text: String, source: Source }`. Response: `{ entry_id: EntryId }`. Add `JsonRpcRequest`/`JsonRpcResponse`/`JsonRpcError` envelope types (matches the JSON-RPC 2.0 spec).
3. **`core`**: write `parse_ingest(text: &str) -> Entry`. For now: returns `Entry { kind: Idea, body: text, … }`. Implement UUIDv7 generation, initial HLC, device ID loading from config or generating a fresh one.
4. **`daemon::storage` module**: SQLite migration 0001 that creates `entries` (id, kind, body, created_at_hlc, created_on_device, last_modified_at_hlc, last_modified_on_device, …). Implement `save(entry)` and `get(id)`. Use `rusqlite` with `bundled`. Enable WAL mode. Lives in `daemon/src/storage/` as a module; promote to its own crate later only if it earns it.
5. **`client`**: connect to local socket via `interprocess`, send a JSON-RPC request, await response. One public function: `send_request(req) -> Result<Response>`.
6. **`daemon`**: open the local socket, accept connections, spawn a tokio task per connection, read JSON-RPC, dispatch `ingest` to a handler that calls `core::parse_ingest` and `storage::save`, send response.
7. **`cli`**: `clap` for arg parsing. One subcommand: `ingest <text>`. Wire it to `client::send_request`. Print the entry ID on success; exit nonzero with a friendly message on daemon-unreachable.
8. **Integration test**: spin up the daemon in a tokio test, send an ingest, assert the row appears in SQLite. This is your first end-to-end test — invest in making it clean because every later phase will copy this pattern.

**Architecture notes**
- The JSON-RPC envelope handling lives in `client` (and a mirror in `daemon`). Don't duplicate the envelope types — define them in `proto` and import.
- The handler in `daemon` is a sync function from request → response. The async I/O is the socket; the business logic is sync. This keeps testability high.
- Migrations: store them as `.sql` files in `crates/daemon/src/storage/migrations/` (since storage starts as a module inside daemon). Use `refinery` or `rusqlite_migration` — both work; the former has a more mature feature set, the latter is lighter.
- HLC implementation: a tuple `(u64 physical_ms, u32 logical, DeviceId)`. Update rules: on each write, `new = max(current_hlc + (0, 1, _), (now_ms, 0, device))`. Total ordering by lexicographic compare.

**Gotchas**
- `interprocess` socket cleanup: on Linux, if the daemon crashes, the UDS file stays around and the next start fails with `EADDRINUSE`. Catch this and `unlink` first, then `bind`. Make this graceful — you'll restart the daemon hundreds of times during dev.
- Don't use `Uuid::new_v4()` anywhere. Force UUIDv7 from day one (use the `uuid` crate's `v7` feature). v4 ids in early data will haunt you when you try to sort or sync.
- WAL mode requires a writable directory (it creates `-wal` and `-shm` sidecar files). If you point the daemon at a read-only path during a test, you'll get a confusing error.
- `serde_json` is happy to parse partial JSON. The wire format needs framing — settle on **length-prefixed JSON** (4-byte big-endian length, then JSON bytes). Don't try to make raw newline-delimited JSON work over a streaming socket; you'll regret it.

**Tips**
- Use `tracing` from the start. Initialize a subscriber in `daemon::main` that respects `RUST_LOG`. Add `tracing::instrument` to handler functions. You'll thank yourself in phase 4a.
- Keep the daemon's main loop tiny: accept → dispatch → respond. All real logic in handler modules.
- Write the integration test as a library helper (`tests/common/mod.rs`) — `spawn_test_daemon() -> TestDaemonHandle`. Reused in every phase.
- For the CLI: use `clap`'s derive macros, not the builder API. Less code, better help output.

**Definition of done**
- `<name>` daemon runs in one terminal. `<name>-cli ingest "hello"` in another returns an ID. A row exists in SQLite at the configured path with HLC and device fields populated. Integration test passes in CI on Linux and macOS.

---

## Phase 2 — Verb grammar

**Pre-flight check**
- Phase 1 complete. Integration test infrastructure in place.
- Decided: the initial verb vocabulary (`idea`, `todo`, `note`, `capture` — start small).
- Decided: the principal-tag prefix list (`project:`, `type:`, `status:`, `priority:`, `when:`, `due:`, `scope:`, `repeat:`).

**Steps in order**
1. **Grammar design first, code second.** On paper or in a markdown file, enumerate ~20 example utterances per verb, the expected parse, edge cases ("idea pro-rails" — is pro-rails the project or part of the body?). Resolve ambiguities. Update the verb table in `core` with this resolved grammar.
2. **`core::parse_verb`**: takes a transcript string, returns a parsed `VerbInvocation { verb, project, principal_tags, free_tags, body }`. Write the test suite *first* (table-driven, one row per example utterance). Make the parser pass.
3. **Extend `proto`**: `Entry` now has `project`, `principal_tags`, `free_tags`. JSON-RPC methods: `ingest` parameters expand to support source flag. New method `confirm(pending_id)`. New method `cancel(pending_id)`.
4. **Streaming subscriptions in `proto`**: define `Subscribe { topic, filter }` request, `Notification { topic, payload }` server-pushed message. The server pushes notifications without a request ID, matching JSON-RPC 2.0 notification semantics.
5. **`daemon`**: handler for `ingest` now calls `core::parse_verb`. If `source = voice`, store the parsed entry in an in-memory `pending` map and return a `Confirmation { pending_id }` response instead of committing. `confirm` commits; `cancel` discards. Set a TTL on pending entries (60s) to avoid leaks.
6. **`daemon`**: subscription manager. Each subscription holds a filter (kind, project, tags). When any entry is created or updated, evaluate it against all open subscriptions; push notifications to matching subscribers.
7. **`cli` subcommands**: `idea <body>`, `todo <body>`, `note <body>`, `capture <body>`. Each is a thin alias that prepends the verb. Add `<name>-cli confirm <id>` and `<name>-cli cancel <id>` for the wrapper script use case.
8. **`cli` dispatch with TTY detection**: when invoked with no arguments, branch on stdin:
   - stdin is a TTY → launch the TUI.
   - stdin is piped → treat input as `ingest` (read stdin, pass as body). This lets `echo "idea — try crdt" | <name>-cli` do the right thing.
   - Explicit `<name>-cli tui` subcommand always launches the TUI regardless of stdin.
9. **`cli` TUI bootstrap**: initial layout: header (project name placeholder, focus indicator placeholder), two panels (Scratch, Recent activity), bottom command line. Start with stub data; wire to real subscriptions next.
10. **TUI wiring**: open two subscriptions on TUI startup — one for "all entries in scratch" (no project), one for "all entries created in the last hour" (recent activity). Each panel renders its subscription's current state and updates on every notification.
11. **TUI command line**: `:`-mode opens an input field. Enter sends the input through the same `ingest` path the CLI uses (source = cli). `Esc` cancels. `q` quits the TUI.

**Architecture notes**
- The parser is pure. Tests don't touch the daemon. This is what "domain pure" looks like in practice.
- `parse_verb` returns a `Result<VerbInvocation, ParseError>`. Errors come back as JSON-RPC errors to the caller. Never panic on bad input.
- Subscription filters are *evaluated server-side*. The client doesn't see entries that don't match. This matters for performance later when there are millions of action-log entries.
- The TUI uses `ratatui` with `crossterm` as the backend. Architecture: a single event loop polling both keyboard input (`crossterm::event::poll`) and subscription notifications (a `tokio::sync::mpsc` channel from the IPC client). Render on every tick.
- Keep TUI state in a single `App` struct. Each panel is a method on `App`. No global state, no `Rc<RefCell<…>>` mess.

**Gotchas**
- The "is `pro-rails` the project or part of the body" problem only resolves if the parser knows the current set of projects. For phase 2, simplify: `for <project>` is the only project syntax. `project:<id>` works in CLI but not voice. Voice users will say "idea for pro-rails." Defer "known-entity matching" until phase 6 (when projects actually exist as first-class state).
- TUI redraws on every key press *and* every notification. Make sure the render path is fast — no SQL queries, no IPC calls. The TUI's local state is the source of truth for what's drawn; updates come from notifications.
- Terminal raw mode and TUI cleanup: if your code panics inside the TUI, the terminal stays in raw mode (no input, no echo, broken). Wrap the TUI's main function in a panic hook that restores the terminal. `crossterm::terminal::disable_raw_mode()` + `LeaveAlternateScreen` on Drop.
- Confirmation flow latency: when source = voice, the user is waiting in front of the screen. Don't make confirmation feel like a round-trip — the daemon should respond in <50ms with the parsed preview.

**Tips**
- For `parse_verb`, **don't write a real parser library** (no `nom`, no `pest`). String split with smart whitespace handling and a switch on the first token is faster to write, faster to debug, and good enough for voice grammar.
- For the TUI, look at `gitui` and `atuin` as references for layout, keybinding, and modal flows. Both are open-source and well-designed.
- `ratatui` has a `TestBackend` — write golden tests of the TUI's rendered output. A snapshot of the rendered cells in a buffer is the assertion. Lets you iterate on layout without manual checking.
- Confirmation UX in TUI: a small modal overlay with the parsed entry preview and `[y]es/[n]o` keybindings. Fast, no prompt-loop awkwardness.

**Definition of done**
- The phase 2 demo (5 steps in the build plan) works end-to-end. The parser test suite has at least 30 cases covering all four verbs plus error cases. The TUI launches, renders, updates live, and responds to `:`-commands. Confirmation flow round-trips for voice-sourced input.

**Phase 2 complete.** Grammar parser, confirmation flow, subscriptions, per-connection concurrency, CLI verb subcommands, TUI (scratch + activity panels, command line, help overlay) all implemented and tested. 49 workspace tests passing.

---

## Phase 3 — Voice via Voxtype

**Pre-flight check**
- Phase 2 complete. Confirmation flow works.
- Voxtype installed on the dev machine. A model downloaded (start with `parakeet` — fast and good).
- Hyprland config understanding: you know where to put keybind definitions.

**Steps in order**
1. Pick the default integration pattern (post_process_command). Write a shell script `voxtype-to-daemon.sh` that reads stdin and calls `<name>-cli ingest --source voice "$(cat)"`. Drop it in `examples/voxtype-route-a/`.
2. Configure a Voxtype profile that uses this script as `post_process_command`. Document the profile in `examples/voxtype-route-a/voxtype-config.toml`.
3. Add a Hyprland keybind that triggers Voxtype's `record start --profile=daemon` (push-to-talk on a chord like `Super+V`). Document in `examples/voxtype-route-a/hyprland-keybinds.conf`.
4. Confirmation UX: simplest possible. The daemon emits a `Confirmation` response; the CLI's ingest path detects this and shells out to `notify-send` with action buttons (Confirm / Cancel). Action buttons map to `<name>-cli confirm <id>` and `<name>-cli cancel <id>`. Document this in the same examples dir.
5. End-to-end manual test: press the keybind, dictate "idea — try cr-sqlite for sync," release. Notification appears. Click Confirm. Open the TUI — the entry is there in scratch.
6. Document the troubleshooting steps for common failures (Voxtype model not loaded, keybind not firing, daemon not running).

**Architecture notes**
- The daemon doesn't know Voxtype exists. From its perspective, an ingest came in with `source: voice`. This separation is by design — swapping Voxtype for another tool changes the wrapper script, not the daemon.
- The notification-with-action pattern works on Linux out of the box via `notify-send`. On macOS the equivalent is harder (no built-in actionable notifications from CLI); the TUI confirmation modal is a fallback. Document both.
- Voxtype profiles map to keybinds. You can have multiple profiles with different post-processors — useful in phase 9 when Route B lands.

**Gotchas**
- Voxtype's `post_process_command` runs in a non-interactive shell. `$PATH` may be minimal. Use absolute paths to `<name>-cli` in the wrapper script, or set `PATH` explicitly.
- Wayland focus loss: when a notification pops up, the focused window doesn't change. So the user's typing context is preserved. This is good; don't try to "fix" it.
- If the notification daemon (Mako, Dunst, etc.) drops the action buttons silently, the user has no way to confirm. Detect this in docs and offer the TUI fallback.
- Notification timeout: if the user doesn't confirm within 60s, the pending entry is dropped. Make this explicit in the notification text ("Confirm within 60s").

**Tips**
- Test the Voxtype integration on a fresh terminal session (not the one you've been developing in) to catch `$PATH` issues.
- Use `pactl list short sources` to verify Voxtype is reading from the right mic.
- The shipped script should `set -euo pipefail` and log errors to a file in `$XDG_RUNTIME_DIR` so failures are debuggable post-mortem.
- For the example Hyprland config: use `bindd` (with description) so the keybind shows up in any keybinding inspector the user has.

**Definition of done**
- The full keybind → dictate → confirm → entry visible in TUI flow works on the dev machine. Documentation in `examples/voxtype-route-a/` is enough that a friend with Voxtype installed can reproduce it.

---

## Phase 4a — Plugin infrastructure

**Pre-flight check**
- Phases 0–3 complete.
- Decided: stdio JSON-RPC as the plugin transport (matches MCP convention, simpler than per-plugin sockets).
- Decided: where plugins live on disk (bundled directory `<install-prefix>/lib/<name>/plugins/` for system plugins; `~/.local/share/<name>/plugins/` for external).
- Decided: manifest delivery — plugin binary invoked with `--manifest` prints JSON to stdout. No parallel files.

**Steps in order**
1. **Manifest type in `proto`**: `PluginManifest { name, version, api_version, verbs, events_subscribed, kinds_owned }`. Stable across daemon versions; api_version field allows the daemon to refuse plugins it can't talk to.
2. **`plugin-sdk` crate**: helpers for plugin authors. Reads JSON-RPC requests from stdin, writes responses to stdout. Routes incoming verbs to user-defined handlers. Attribute macros `#[verb]`, `#[on_event]` that collect into a compile-time manifest. A `--manifest` short-circuit at startup: if argv includes `--manifest`, print the manifest as JSON and exit before anything else runs.
3. **`daemon` plugin manager**:
   - At startup, scan the bundled and user plugin directories.
   - For each binary, invoke with `--manifest` and parse the JSON output.
   - Validate: api_version compatible, no verb-name collisions, event topic prefixes match plugin name, no kind-ownership collisions. Refuse on any violation with a clear error.
   - For accepted plugins, spawn as subprocess (without `--manifest`) and start the JSON-RPC conversation.
   - Maintain `PluginHandle { manifest, child_handle, stdin_tx, stdout_rx }` per plugin.
4. **Verb routing through plugins**: when a parsed `VerbInvocation` has a verb owned by a plugin, the daemon forwards it over JSON-RPC, awaits `VerbResult`, commits to storage. The verb-routing path is unified — the verb router doesn't care if the verb is implemented in-daemon or by a plugin.
5. **Plugin lifecycle handling**:
   - Subprocess crash detection: read pipe closed → mark plugin dead, log error.
   - One automatic restart with exponential backoff (1s, then 5s; give up after second crash).
   - Graceful shutdown on daemon SIGTERM: send SIGTERM to children, wait 5 seconds, SIGKILL stragglers. Process-group handling on Linux (`setpgid`) so the daemon and its children form one group.
6. **Governance enforcement** in code: event topics must start with `<plugin_name>.`. Verb registration is rejected on duplicates. Kind ownership is unique.
7. **`plugins/hello` example plugin**: registers one verb `hello`, responds with `"hello {arg}"`. Lives in the workspace as the canonical reference and as the test subject.
8. **Test harness**: `tests/common/plugin.rs` helper that spawns a plugin, sends a JSON-RPC request, asserts on the response or on a crash. Deterministic — no `sleep`, use channel handshakes for "plugin is ready."
9. **CI: run plugin tests on Linux and macOS.** Cross-platform subprocess differences will bite; better to catch them now.

**Architecture notes**
- The plugin manager is the *only* place that knows about subprocesses. The rest of the daemon talks to plugins through the manager's API.
- Reads through `storage` are direct (no plugin involvement). Writes that come from a verb go through the plugin handler. Plugins implement behavior; reads are unrestricted.
- Plugin stderr is piped into the daemon's `tracing` subscriber so logs are unified. Each log line gets a `plugin=<name>` field.
- The `--manifest` flag pattern means a plugin's manifest is *whatever its binary prints* — impossible for the manifest to drift from the code.

**Gotchas**
- **Stdout buffering.** Plugin authors will accidentally `println!` for debug output, corrupting the JSON-RPC stream. The SDK should panic with a clear error message if anyone calls `println!`, and force `eprintln!` for debug. Document this loudly in the plugin author guide.
- **Zombie processes.** If the daemon crashes, plugin subprocesses can become orphans. The process-group setup ensures that when the daemon group dies, children die with it on Linux. macOS process group semantics are slightly different — test explicitly.
- **Closed-pipe blocking.** Reading from a closed pipe can block indefinitely on some platforms. Use `tokio::io::AsyncRead` with explicit timeouts. The deterministic test harness will catch this fast.
- **Manifest validation must be strict.** A plugin with a malformed manifest, or claiming an already-claimed verb, must fail loudly at load time — not at runtime when someone invokes that verb. Strict-mode loading.
- **Cross-platform signal handling.** SIGTERM on Linux/macOS, no SIGTERM equivalent on Windows. Either skip Windows in 4a or use `tokio::process::Child::kill()` (cross-platform but less graceful).

**Tips**
- Build the `hello` plugin and the plugin SDK together. They co-evolve. Don't try to spec the SDK perfectly first — iterate against `hello` as the smallest possible client.
- Look at `rmcp`'s stdio transport source for the JSON-RPC-over-stdio framing — solves length-prefix framing, async stdio, the same problem.
- The test harness is the most important deliverable of this phase. Every later plugin phase reuses it. Invest the time.

**Definition of done**
- `hello` plugin spawns, manifest validates, verb invocation round-trips correctly. Killing the plugin causes one automatic restart; killing twice causes the daemon to give up and log. Daemon shutdown cleans up all plugin children. CI passes on Linux and macOS.

---

## Phase 4b — Core lifecycle verbs + TUI task views

**Pre-flight check**
- Phase 4a complete. Plugin infrastructure proven by `hello`.
- Verb taxonomy understood: lifecycle verbs (`done`, `cancel`, `block`, `unblock`) are core daemon handlers, not plugins.
- Status values decided: `open`, `done`, `cancelled`, `blocked` — stored as `status:` principal tag.

**Steps in order**
1. **Verb parser extension in `core`**: recognize `done`, `cancel`, `block`, `unblock` as known lifecycle verbs. Return `VerbInvocation { verb: "done", kind: None, body: "<id>", ... }`. They have `kind: None` like unknown verbs but route to a core mutation handler.
2. **Mutation handler in `daemon/src/handler/mutate.rs`**: `handle(state, invocation) -> Result<IngestResponse, JsonRpcError>`. Parses `invocation.body` for the entry ID (first token), fetches the entry from storage, validates it's a lifecycle-bearing kind (`EntryKind::Todo` for now), writes the new `status:` principal tag via `storage.update()`, publishes `EntryChange::Updated` to subscribers.
3. **Ingest dispatcher priority** in `daemon/src/handler/ingest.rs`:
   - plugin-owned verb? → plugin handler
   - known lifecycle verb? → mutation handler
   - `kind` is Some? → creation handler
   - else → `ERR_PARSE "unknown verb"`
4. **`core::TaskView`**: read-only struct derived from `Entry { kind: Todo }`. Fields: `status` (from `status:` tag), `priority`, `when_today`, `project`, `body`. Pure function `TaskView::from_entry(entry: &Entry) -> Option<TaskView>` — returns `None` if not a Todo.
5. **`cli` subcommands**: `done <id>`, `cancel <id>`, `block <id>`. Each sends an ingest request with the appropriate verb and entry ID as body. Also `tasks list [--project ...] [--status ...] [--when ...]` which queries storage directly (not via verb path).
6. **TUI Today panel**: subscribes to `kind:Todo`. Client-side filter: `status=open AND when:today`. Ordered by priority desc, captured_at asc. Keystrokes: `d` (done), `c` (cancel), `b` (block).
7. **TUI Tasks panel** (press `t`): same subscription, different filter controls. Shows all todos with a filter bar. Same keystrokes.
8. **Shared task cache in TUI**: both panels read from one `Vec<Entry>` updated by a single shared subscription. Filter applied at render time. Avoids the "duplicate notification" bug from Phase 2 lessons (two overlapping subscriptions both firing on the same entry).
9. **End-to-end integration test**: `todo for test — finish auth` → `done <id>` → assert `status:done` in SQLite → assert subscription notification received.

**Architecture notes**
- Lifecycle verbs never touch the plugin manager. The ingest dispatcher checks the plugin router first, then checks `is_lifecycle_verb(verb)` (a hard-coded match arm — not configurable), then falls through to creation.
- `storage.update()` was added in Phase 4a for plugin UPDATE responses. Lifecycle mutations use the same path — no new storage primitives needed.
- `TaskView` in `core` has no I/O — pure derivation from `Entry`. Tests are table-driven with hand-constructed entries.
- The shared task cache pattern avoids duplicate subscriptions. One subscription on `kind:Todo`; both panels filter from the same in-memory cache.

**Gotchas**
- Lifecycle verb on wrong kind: return `ERR_PARSE` with "done only applies to lifecycle-bearing entries (got: Idea)." Never silently succeed on the wrong kind.
- Lifecycle verb with unknown entry ID: return `ERR_STORAGE` with "entry not found: <id>."
- `block` on an already-blocked task: idempotent — write `status:blocked` again, no error.
- `done` on an already-done task: idempotent.
- TUI keystroke `d`/`c`/`b` on a nil-UUID (from a plugin Noop response): guard against it — check ID before sending.

**Tips**
- The entry ID in `done <id>` is long (UUID). In the TUI, show only the first 8 chars for readability, but always send the full UUID to the daemon.
- For `tasks list --json`, NDJSON output is the test scaffold — pipe into `jq`, assert on fields.
- Write `TaskView::from_entry` tests before implementing TUI panels — the panels depend on it.

**Definition of done**
- `todo` + `done`/`cancel`/`block` round-trip correctly through the core mutation handler. TUI Today and Tasks panels update live on status changes. `tasks list` CLI filters work. Integration test passes.

---

## Phase 4c — Entry CRUD + TUI search and filters

**Pre-flight check**
- Phase 4b complete. Lifecycle mutations round-trip. TUI has Scratch and Tasks views.
- Understand the `VerbInvocation` positional-arg problem: `update <id> -- new body` currently loses the `<id>` token because the separator path drops unrecognized header tokens. Must fix before CRUD verbs exist.
- Decided: `update` replaces body text only; `tag`/`untag` mutate tags; `delete` is permanent (no soft-delete in MVP).

**Steps in order**
1. **`VerbInvocation` positional field** in `crates/braint-core/src/parse/verb.rs`: add `positional: Vec<String>` to the struct. When a separator (`--`) is present, collect tokens before the separator that aren't recognized as tags into `positional` rather than discarding them. Update all existing call sites to ignore the new field (they already destructure only named fields). Add tests covering `"update <uuid> -- new body"` — positional should be `[<uuid>]`, body should be `"new body"`.

2. **`is_crud_verb()` predicate** in `core/parse/verb.rs`: match arm on `"view" | "update" | "delete" | "tag" | "untag"`. Export from `core/parse/mod.rs` and `core/lib.rs`.

3. **`Storage::delete(id)`** in `crates/braint-daemon/src/storage/mod.rs`: `DELETE FROM entries WHERE id = ?`. Returns `Ok(true)` if a row was deleted, `Ok(false)` if not found. Also emit `EntryChange::Deleted` from the handler (not storage).

4. **`EntryChange::Deleted` variant** in `proto`: add to the enum. Update `subs.publish()` call sites in the daemon.

5. **`handler/crud.rs`** — five sub-handlers dispatched by verb:
   - `view`: fetch entry from storage, return `IngestResponse::Committed` (body contains the serialized entry text). Client-facing shortcut for inspecting an entry without going through the TUI.
   - `update`: parse positional[0] as entry ID, body as new body text. Fetch, replace body, update HLC, `storage.update()`, publish `Updated`.
   - `delete`: parse positional[0] as entry ID. Fetch (validate exists), `storage.delete(id)`, publish `Deleted`.
   - `tag`: parse positional[0] as entry ID, remaining body tokens as `key:value` principal tags or free tags. Merge (deduplicate by key for principal tags), `storage.update()`, publish `Updated`.
   - `untag`: parse positional[0] as entry ID, body tokens as tag patterns to remove. Remove matching tags, `storage.update()`, publish `Updated`.

6. **Ingest dispatcher priority** in `handler/ingest.rs` (after lifecycle, before creation):
   - `is_crud_verb(verb)?` → `crud::handle(state, invocation)`
   - Final ordering: plugin → lifecycle → crud → creation → ERR_PARSE

7. **CLI subcommands** in `crates/braint-cli/src/args.rs` and `commands/`:
   - `braint view <entry_id>` — pretty-print entry
   - `braint update <entry_id> -- <new body>` — replace body
   - `braint delete <entry_id>` — remove entry
   - `braint tag <entry_id> <key:value> [...]` — add tags
   - `braint untag <entry_id> <pattern> [...]` — remove tags
   - Map each to `ingest::run(verb, ...)` like lifecycle does.

8. **TUI search mode** (`/` key, any view): enter a `SearchMode` variant in `AppView`. Render a search bar at the bottom. On each keystroke, filter the current view's entries client-side (case-insensitive substring on body, no IPC call). Esc exits search, restoring the unfiltered view. The filter is ephemeral — clears on view switch.

9. **TUI kind filter in Scratch** (`f` key, Scratch view): cycle through `[All, Ideas, Todos, Notes, Captures]`. Render filter indicator in Scratch panel title. Applied on top of search filter.

10. **TUI status filter in Tasks** (`s` key, Tasks view): cycle through `[Open, Done, Blocked, Cancelled, All]`. Default is `Open`. All Tasks panel shows the current status filter. Today panel always shows `open + when:today` (unaffected by `s`).

11. **TUI entry detail overlay** (`Enter` key, any list): render a full-screen overlay with the selected entry's fields: id, kind, project, body, status, tags, timestamps. Keybindings in overlay: `d`/`c`/`b` for lifecycle (if Todo), `D` for delete (confirm prompt), `e` for edit body (opens inline edit field), `Esc` to close.

12. **Subscription update for Deleted events**: TUI panels listening to entry changes must remove the entry from their local cache when `EntryChange::Deleted` arrives. Update `on_change` in `TasksPanel` and the Scratch/Activity panels.

**Architecture notes**
- `positional: Vec<String>` solves the ID-passing problem generically. CRUD verbs all follow the pattern `verb <id> [-- ...]`. Lifecycle verbs continue using `invocation.body` (first token) since they predate positional. Don't migrate lifecycle — it works and tests cover it.
- `crud::handle` is a match on `invocation.verb`, not five separate files. Keeps routing transparent. Each arm is small enough that splitting would add indirection without clarity.
- TUI search is purely client-side: no new IPC method, no query path, just `.filter()` over the local cache. Fast, no latency. Only limitation: doesn't search entries not already loaded. Acceptable for MVP.
- The detail overlay reuses the same `TaskView`/`Entry` types. No new protocol. It just renders more fields from what the TUI already has in its cache.

**Gotchas**
- `delete` is permanent and not currently undoable. Guard the CLI with `--confirm` flag or a `y/N` prompt; guard the TUI with a `D` → `Delete? [y/N]` inline confirm inside the overlay. Never delete on first keypress.
- `update` verb conflict with existing Rust ecosystem conventions: `update` might shadow or confuse if a user types it interactively in the `:` command line. The dispatch path is fine; just make sure the help overlay in the TUI and `--help` output in CLI are clear about the `-- body` separator requirement.
- `untag` pattern semantics: decide now whether `untag <id> status` removes all `status:*` tags or requires the full `status:done` form. Recommendation: full value match only, to avoid accidental mass removal. Document this.
- When `Deleted` fires, any TUI panel showing that entry must remove it synchronously on the next render. A stale entry in the cache that's been deleted will cause errors on lifecycle or tag operations.
- `tag` deduplication: for principal tags with keys (e.g. `status:`, `priority:`), two `status:` values don't make sense. On `tag`, remove existing same-key principal tags before appending. For free tags, allow duplicates? No — deduplicate free tags by value too.

**Tips**
- Implement `view` CLI before the TUI detail overlay — it's a quick sanity check on the fetch path.
- For the inline edit field in the TUI overlay, a simple `String` buffer with character-by-character input is enough. No need for a full text editor widget — the body is one line.
- Search filter debouncing: no need for a timer in the TUI since it's client-side and instant. Just re-filter on every keypress.
- Test `tag`/`untag` round-trips in integration tests before wiring the TUI — the tag mutation path is fiddly with JSON encoding.

**Definition of done**
- `update`, `delete`, `tag`, `untag`, `view` verbs work via CLI and are covered by integration tests. TUI `/` search filters live in any view. TUI `f` cycles kind filter in Scratch. TUI `s` cycles status filter in Tasks. TUI `Enter` opens detail overlay with lifecycle actions and delete confirm. Deleted entries disappear from TUI panels on next notification.

---

## Phase 4d — TUI tag/untag, kind edit, tag filter

**Pre-flight check**
- Phase 4c complete. Detail overlay works. CRUD verbs (view/update/delete/tag/untag) wired end-to-end.
- Understand the current detail overlay state machine: `detail_entry`, `delete_confirm`, `edit_buffer` in `App`. The new tag modes will follow the same pattern — new fields, priority dispatch in `handle_key`.
- Decide now: `retype <id> <kind>` is a standalone verb that the handler translates internally into an `update` call with kind change. It does NOT need to be surfaced as a CLI subcommand in Phase 4d (can add later). The update handler itself learns to read `kind:` from `invocation.tags.principal`.

**Steps in order**

1. **Extend `update` handler to accept `kind:` tag** in `handler/crud.rs`:
   - After setting `entry.body`, check `invocation.tags.principal` for a `PrincipalTag::Type(_)` — no, that's the `type:` prefix which is different. Need a dedicated `kind:` prefix.
   - Wait: `PrincipalTag` has no `Kind` variant. Add `Kind(String)` to `PrincipalTag` in `proto/entry.rs`, update `prefix()` / `value()` / `Display` impls, and add the `"kind:"` parsing arm in `core/parse/verb.rs`. The string values are the serde snake_case names: `"idea"`, `"todo"`, `"note"`, `"capture"`.
   - In `handle_update`: if `invocation.tags.principal` contains `PrincipalTag::Kind(k)`, parse it to `EntryKind` and set `entry.kind`. If body is empty (no `--`), skip the body replacement.
   - Unit tests: `"update <id> kind:todo"` → kind changes, body unchanged; `"update <id> kind:todo -- new body"` → both change.

2. **`retype` verb** in `core/parse/verb.rs`:
   - Add `"retype"` to `is_crud_verb()`. It parses like other CRUD verbs — `kind: None`, no separator needed.
   - Grammar: `retype <id> <kind_name>`. The `<kind_name>` token (idea/todo/note/capture) is unrecognized by the header parser → falls into `body_accum`. In `handle_retype` (or fold into the crud `match`): parse `body.split_whitespace()` as `[id, kind_str]`. Construct a synthetic `PrincipalTag::Kind(kind_str)` and call the same update logic.
   - Add `Retype { entry_id: String, kind: String }` CLI subcommand, dispatched as `"retype {id} {kind}"` through ingest.

3. **TUI detail overlay — tag-add mode** (`+` key):
   - New field in `App`: `tag_input: Option<String>` — `Some` while tag-add input is active.
   - Priority in `handle_key`: check `tag_input.is_some()` above `delete_confirm` (same tier as `edit_buffer`). Handler: letters/backspace → buffer; Enter → send `"tag {id} {input}"` via ingest, clear buffer; Esc → clear buffer.
   - Rendering in `render_detail`: when `tag_input.is_some()`, show existing tags line as-is, then below it a highlighted input row `  [+] <tag_input>_`. Hint line: `  Enter: apply  Esc: cancel`.

4. **TUI detail overlay — tag-remove mode** (`-` key):
   - New fields in `App`: `tag_remove_active: bool`, `tag_remove_items: Vec<String>` (flattened list of all current tags as display strings), `tag_remove_selected: usize` (cursor), `tag_remove_toggled: std::collections::HashSet<usize>` (indices to remove).
   - When `-` pressed: build `tag_remove_items` from `detail_entry.tags` — each principal tag as `"prefix:value"`, each free tag as `"#value"`. Set `tag_remove_active = true`.
   - Keys: `j/k` move cursor; `Space` toggles selection; `Enter` sends `"untag {id} {selected_items joined by space}"` via ingest; `Esc` cancels.
   - Rendering: replaces the hint line area with a small scrollable list of tag chips. Selected items shown with `[x]`; unselected with `[ ]`. Cursor row highlighted.
   - Rebuild `tag_remove_items` every time `detail_entry` changes (after ingest response updates the cached entry).

5. **TUI detail overlay — kind-cycle** (`K` key):
   - No new state needed. `K` sends `"retype {id} <next_kind>"` via ingest. Next-kind cycle: idea → todo → note → capture → idea. After success, update `detail_entry.kind` locally (optimistic).
   - Add to hint line: `[K] cycle kind`.

6. **TUI tag filter** (`#` key, any view):
   - New field in `App`: `tag_filter: String`. Behaviour mirrors `search_query` — a persistent substring filter on tag strings (both principal `"prefix:value"` and free `"#value"` representations).
   - `#` key: enter `Mode::TagFilter` (new mode variant), clear `tag_filter`, type input, Esc clears and exits, Enter exits keeping filter.
   - Apply in `render_scratch`: after kind filter and search query, additionally filter entries where any tag string contains `tag_filter` (case-insensitive).
   - Apply in `render_all_tasks` and `render_today`: same additional filter.
   - Show tag filter indicator in header alongside search indicator: `  #"foo"`.
   - Add to help overlay keybindings.

**Architecture notes**
- `PrincipalTag::Kind(String)` is the cleanest path for passing kind-change intent through the existing verb grammar without a new protocol surface. It goes through `invocation.tags.principal` just like `Status`, `Priority`, etc. The `update` handler is the single writer; `retype` is a thin parser alias.
- Tag-add and tag-remove are two different interaction shapes deliberately. Add is freeform (you invent new values); remove is constrained (you can only remove what exists). Implementing both as text input would make remove error-prone — typos silently no-op instead of failing visibly.
- `tag_remove_items` is rebuilt from `detail_entry` each time `detail_entry` is set. After a successful `untag` response, the subscription fires and `tasks.on_change` / `scratch.on_change` update the cached entries. The overlay's `detail_entry` is a snapshot — update it manually on successful untag (same pattern as `edit_buffer` does for body).
- The tag filter (`tag_filter`) is independent of search (`search_query`). Both apply simultaneously. This avoids a combined syntax the user has to remember.

**Gotchas**
- `PrincipalTag::Kind` must survive serde round-trips. Match the pattern of other variants: `#[serde(rename_all = "snake_case", tag = "k", content = "v")]`. The value stored is the kind string, not an enum — keeps the proto layer from depending on `EntryKind` parsing logic.
- `retype <id> <kind>` with an invalid kind string: the handler should return `ERR_PARSE "unknown kind: <value>"`. Document valid values in the help text.
- Tag-remove cursor bounds: after `untag` removes tags, `tag_remove_items` shrinks. Guard `tag_remove_selected` against out-of-bounds before each render.
- `tag_filter` applies to rendered tag strings, not raw JSON. Compute the display string (`prefix:value` or `#value`) for each tag before matching — same strings shown in the overlay.
- Kind cycle in the overlay doesn't re-fetch the entry — it sends ingest and optimistically updates `detail_entry.kind`. If the ingest fails, revert the optimistic update and show error in status bar.

**Tips**
- Build tag-add first (simpler), test it, then tag-remove. They share the ingest path but different UI shapes.
- The tag-remove list can be very short (most entries have 1–4 tags). No need for virtualization or scrolling logic for MVP.
- Add `Mode::TagFilter` between `Mode::Search` and `Mode::Normal` in the match arms — similar dispatch pattern to search.
- Test `retype` end-to-end with an integration test before wiring the TUI — the `kind:` tag parsing path is new and subtle.

**Definition of done**
- `update <id> kind:todo` and `retype <id> todo` change entry kind. TUI detail overlay: `+` adds tags via inline input, `-` shows selectable tag list for removal, `K` cycles kind. `#` opens tag filter bar that narrows all views by tag substring. Integration tests cover retype + kind-update. TUI tests cover new overlay modes.

---

## Phase 4e — TUI redesign: Inspector layout

**Pre-flight check**
- Phases 4a–4d complete. CRUD, tag overlay, kind cycle, detail popup all working.
- Read current `App::render()` in `crates/braint-cli/src/tui/app.rs` — 4-zone layout (header, body, cmdbar, status).
- Web reference in `examples/web/`: `web.png` + source JSX/CSS for layout/color/interaction reference.
- Decided: detail panel moves from popup-only → persistent bottom strip (4 lines); popup stays for `Enter` (full edit controls).
- Decided: panel focus replaces `AppView + TaskFocus` with `PanelFocus { Left, Today, Activity }`.
- Decided: left panel uses ratatui `Tabs` widget for kind tabs (all/scratch/notes/ideas).
- Decided: colors map to ANSI named colors (no `Color::Rgb`) for terminal compatibility.
- Decided: 3 built-in color presets selectable from config; accent + secondary are the user-facing knobs.
- Decided: add `throbber-widgets-tui = "0.11"` dep for animated connection dot in topbar.

**Steps in order**

1. **`tui/theme.rs`** — `Theme` struct, 3 presets, color/glyph helpers. No rendering logic.

   **`Theme` struct** — all fields are named ANSI `Color` values:
   ```rust
   pub struct Theme {
       pub accent:           Color,  // primary — brand name, focused border, selected tab
       pub secondary:        Color,  // secondary — kind badges, detail strip labels
       pub border_dim:       Color,  // unfocused panel border (always DarkGray)
       pub status_open:      Color,
       pub status_done:      Color,
       pub status_blocked:   Color,
       pub status_cancelled: Color,
   }
   ```
   Focused panel border = `theme.accent` (matches web: active border uses the accent color).
   No separate `border_active` field — use `theme.accent` directly everywhere.

   **3 built-in presets** (selectable via config key `theme = "violet" | "gruvbox" | "nord"`):
   - **`violet`** (default — matches web design):
     accent=Magenta, secondary=Blue,
     status: open=Green, done=DarkGray, blocked=Yellow, cancelled=DarkGray.
   - **`gruvbox`** (warm, earthy):
     accent=Yellow, secondary=Green,
     status: open=Green, done=DarkGray, blocked=Magenta, cancelled=DarkGray.
   - **`nord`** (cool, icy):
     accent=Cyan, secondary=Blue,
     status: open=Cyan, done=DarkGray, blocked=Yellow, cancelled=DarkGray.

   **Loading**: read from `~/.config/braint/config.toml` field `[tui] theme = "violet"`. Parse in `tui/mod.rs` before creating `App`. Default to `violet` if absent or unknown.

   **Helpers** (take `&Theme` as first arg):
   - `kind_color(theme, kind) -> Color`: Idea=accent, Todo=secondary, Note=Yellow, Capture=White.
   - `status_color(theme, status: &str) -> Color`: delegates to `theme.status_*`.
   - `status_glyph(status: &str) -> &'static str`: open=`"●"`, done=`"✓"`, blocked=`"⊘"`, cancelled=`"✗"` — glyphs are theme-independent.
   - `kind_badge(kind) -> &'static str`: `"[idea]"` / `"[todo]"` / `"[note]"` / `"[cap ]"` (padded for alignment).
   - `time_ago(secs_since_epoch: u64) -> String`: "just now" / "Xm" / "Xh" / "Xd" / "old". Uses `std::time::SystemTime`.

   **`App` carries `theme: Theme`** — set at startup, read by all render functions.

   **`throbber-widgets-tui`**: add `ThrobberState` to `App` (default). In `render_topbar`, when `daemon_connected == false`, render `Throbber` in place of the static `●`. Call `throbber_state.calc_next()` in the tick loop. Glyph set: `BRAILLE_SIX_DOUBLE` or `CLOCK` — pick one that reads as "connecting…".

2. **`PanelFocus` enum** in `app.rs` — replaces `TaskFocus`.
   - `pub enum PanelFocus { Left, Today, Activity }`.
   - `App.panel_focus: PanelFocus` (default `Left`).
   - `AppView` simplifies: `Inspector` (default, shows 3-panel layout) and `Tasks` (full-screen task list). Remove old `Scratch` variant; the left panel covers it.
   - `App::selected_entry()` — returns `Option<Entry>` based on `panel_focus`: left→scratch cursor, today→today cursor, activity→`None` (activity is view-only in 4e).

3. **Layout skeleton** in `App::render()` — establish 4 vertical zones before filling content:
   ```
   ┌─────────────────────────────────────────────────────────┐  topbar   Length(1)
   │  braint · inspector · focus: — ·               ● 14:32 │
   ├───────────────────────────────┬─────────────────────────┤
   │  [all][scratch][notes][ideas] │  Today (3)              │  body     Min(0)
   │  > ● [idea] entry text   2m  │  > ✓ finish auth   high │  L: 60%
   │    ✓ [todo] another      1h  │    ● write tests   med  │  R: 40%
   │    ● [note] some note    3d  ├─────────────────────────┤  R-top:50%
   │                              │  Activity               │  R-bot:50%
   │                              │  + [idea] captured…     │
   ├──────────────────────────────┴─────────────────────────┤  detail   Length(4)
   │  ● idea · pro-rails · abc12345 · created 2m            │
   │  Body: full selected entry body text here              │
   │  Tags: #rust  priority:high  status:open               │
   │  [Enter] open detail  [d/c/b] lifecycle  [e] edit body │
   ├─────────────────────────────────────────────────────────┤  footer   Length(1)
   │  [j/k] nav  [Tab] panel  [/] filter  [:] cmd  [?] help │
   └─────────────────────────────────────────────────────────┘
   ```
   Outer constraints: `[Length(1), Min(0), Length(4), Length(1)]`.
   Body horizontal split: `[Percentage(60), Percentage(40)]`.
   Right column vertical split: `[Percentage(50), Percentage(50)]`.

4. **Topbar** redesign:
   - Left: `braint` (styled Magenta bold) ` · ` `inspector` (dim) ` · focus: ` dim + current focus or `—`.
   - Right (right-aligned via Span): connection dot (`●` green = connected, `●` red = unreachable), entry count, clock (HH:MM from `chrono` or `std::time`). No `chrono` dep yet — use `std::time` for basic HH:MM if possible, else omit clock for now.
   - Active search/tag-filter indicators inline: `  /"query"` and  `  #"tag"`.

5. **Left panel** — tabbed entry list:
   - `Tabs::new(vec!["all (N)","scratch (N)","notes (N)","ideas (N)"]).select(tab_idx)` rendered above the list.
   - Entry list below tabs. Each row as a colored `Line`:
     `  {status_glyph:colored}  {kind_badge:colored}  {body_preview}  {project_tag:dim}  {time_ago:dim}`
   - `body_preview` truncated to fill available width (compute from `area.width`).
   - Highlight: `Style::default().bg(Color::DarkGray).add_modifier(Modifier::BOLD)`.
   - Border: `BORDER_ACTIVE` when `panel_focus == Left`, else `BORDER_DIM`.
   - `[` / `]` keys cycle tabs: all→scratch→notes→ideas→all.
   - Tab state: `App.inspector_tab: usize` (0=all, 1=scratch, 2=notes, 3=ideas). `KindFilter::All/Idea/Note/Capture` maps from index.
   - "all" tab merges `scratch.entries` + any notes/ideas in scratch (for now: same as current `scratch.entries` since notes aren't yet a separate store). Post-phase-5 this widens. For 4e: "all" = scratch entries, "scratch" = same, "notes" = entries with `kind:Note`, "ideas" = entries with `kind:Idea`.

6. **Today panel** (right-top):
   - Compact rows: `{status_glyph:colored}  {body_preview:<40}  {priority:dim}`
   - Active border Cyan when `panel_focus == Today`.
   - When empty: `"  Nothing for today."` (dim).
   - `d` / `c` / `b` send lifecycle verb for currently selected today-task (same as before, just now scoped to `panel_focus == Today`).

7. **Activity strip** (right-bottom):
   - Stores `Vec<(String, Color)>` — pre-formatted line + color (green=created, yellow=updated, red=deleted).
   - Rows: `{action_glyph:colored}  {kind_badge}  {body_preview}`.
   - Active border Cyan when `panel_focus == Activity`.
   - `j/k` scroll the activity list when focused (no cursor highlight — just scroll offset).
   - View-only: no detail strip update, no `Enter`.

8. **Detail strip** (persistent, 4 lines) — `render_detail_strip(f, area, selected: Option<&Entry>)`:
   - No entry selected: dim placeholder `"  Navigate to an entry to see details."`.
   - Entry selected:
     - Line 1: `  {status_glyph}  {kind_badge}  ·  {project or "—"}  ·  {id[..8]}  ·  created {time_ago}  ·  modified {time_ago}`
     - Line 2: `  Body: {body}` (wrapped to area width via `Paragraph::new(...).wrap(Wrap { trim: true })`).
     - Line 3: `  Tags: {tags joined by "  " or "—"}`.
     - Line 4: hint line (same content as footer, but entry-specific: lifecycle keys if Todo, etc.).
   - This replaces the old `status` bar and `cmd` bar in normal mode. Command/search modes overlay line 4.

9. **Footer bar** (1 line, context-sensitive) — `render_footer(f, area, mode, panel_focus)`:
   - `Mode::Command` → `:{command}_` (yellow).
   - `Mode::Search`  → `/{query}_` (yellow).
   - `Mode::TagFilter` → `#{query}_` (yellow).
   - `Mode::Normal`, `PanelFocus::Left`     → `[j/k] nav  [[]]] tabs  [/] filter  [Tab] panel  [Enter] detail  [t] tasks  [?] help  [q] quit`.
   - `Mode::Normal`, `PanelFocus::Today`    → `[j/k] nav  [d] done  [c] cancel  [b] block  [Tab] panel  [Esc] inspector`.
   - `Mode::Normal`, `PanelFocus::Activity` → `[j/k] scroll  [Tab] panel  [Esc] inspector`.
   - Style: `Color::DarkGray` text on default bg. Key hints styled `Color::Cyan` bold (use multiple `Span`s).

10. **Panel focus navigation** — update `handle_key` in `event_loop.rs`:
    - `Tab` → `PanelFocus::Left → Today → Activity → Left` (cycle forward).
    - `BackTab` (Shift+Tab) → reverse cycle.
    - `h` / `l` while in Today or Activity → jump to Left panel.
    - `j` / `k` dispatch to whichever panel is focused.
    - `[` / `]` in Left panel → cycle `App.inspector_tab` (0–3).
    - `t` → toggle `AppView::Inspector ↔ Tasks` (full-screen task list).
    - `Esc` from Today or Activity → return focus to Left.

11. **Tasks full-screen view** (`AppView::Tasks`) — minimal redesign:
    - Full-width `Block` with title `Tasks ({n}/{total}) [s: {filter}]`.
    - Table-like rows using colored `Span`s: `{status_glyph}  {body:<50}  {project:<15}  {priority:>4}  {when:>8}`.
    - Footer hints: `[j/k] nav  [d/c/b] lifecycle  [s] status filter  [t] back  [Enter] detail  [?] help`.
    - Detail strip still renders at the bottom (same 4-line zone).
    - `t` returns to `AppView::Inspector`.

12. **Wiring and cleanup**:
    - Remove the old `render_activity` / `render_scratch` / `render_today` / `render_all_tasks` functions (replaced by new implementations).
    - Update `App::render()` to use the new zone layout and dispatch to new render functions.
    - Update all `match self.view` and `match self.tasks.focus` arms in `event_loop.rs`.
    - `App.status: String` field no longer rendered separately — fold into detail strip line 4 or footer.
    - Ensure `render_detail` popup (the overlay from 4c/4d) is unchanged — still triggered by `Enter`.

**Architecture notes**
- `theme.rs` exports `Theme`, three `const` presets (`VIOLET`, `GRUVBOX`, `NORD`), and `Theme::from_name(s: &str) -> Theme` (returns `VIOLET` on unknown). Config parsing in `tui/mod.rs` — `theme.rs` has no I/O. Focused border = `theme.accent` everywhere — no separate constant needed.
- `throbber-widgets-tui` dep is CLI-only (in `braint-cli/Cargo.toml`). Workspace dep declared in root `Cargo.toml`.
- Detail strip reads `App::selected_entry()` once per render frame, caches as `Option<Entry>`. Avoids double-borrow with list state.
- `Tabs` widget in ratatui 0.30: `Tabs::new(vec![Line::from("all"), ...]).select(idx).highlight_style(...)`. Divider defaults to `|`; keep default.
- The activity strip swaps from `Vec<String>` to `Vec<(String, Color)>` — update `ActivityPanel::push()` to include the color.
- `App.inspector_tab` is independent of `App.kind_filter`. Tab selects which entries populate the left panel; `kind_filter` is removed (the tab replaces it). The `KindFilter` enum can stay for the `is_crud_verb` path but the UI cycling via `f` key is superseded by tab navigation.
- `time_ago` needs a "now" baseline. Use `std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()` — compare against entry's `created_at_hlc.physical_ms / 1000`.

**Gotchas**
- `PanelFocus::Activity` + `j/k`: the activity list needs its own scroll offset (`App.activity_scroll: usize`). Use a `ListState` or a plain `usize` offset — plain offset is simpler since activity is view-only.
- `Tabs` widget renders above the list, consuming ~1 row of the left panel's height. Account for this in the split: render tabs in a `Length(1)` sub-rect at the top of the left panel, list in the remainder.
- After removing `AppView::Scratch`, grep for all uses of `AppView` in `event_loop.rs` — several key handlers branch on it. Replace with `panel_focus` checks.
- Entry rows in the left panel: the kind_badge takes 7 chars, status_glyph 2 chars, spaces and separators add up. At 80 cols with 60% left panel = ~48 usable cols. Body preview must truncate aggressively. Compute: `body_width = area.width.saturating_sub(16)` where 16 accounts for glyph+badge+project+time.
- `time_ago` called every render frame for every visible entry. Keep it cheap — just integer arithmetic on u64, no allocations in the hot path beyond the returned `String`.

**Tips**
- Implement steps 1–3 first (theme + layout skeleton) without any content. Check column proportions at different terminal widths (`resize` to 80, 120, 200 cols).
- Step 4 (Tabs): verify the `Tabs` widget API in ratatui 0.30 source before writing code — the exact constructor may differ from 0.29.
- Use `cargo run -- tui` with the daemon running to visually test during development. The `TestBackend` render tests catch regressions but visual testing catches proportions.
- The detail strip's 4-line height is intentionally fixed. If body is long, it wraps and the tag line may be pushed off — that's acceptable (tags are also in the popup).

**Definition of done**
- Inspector layout: left tabbed list + today + activity all visible simultaneously. Proportions: ~60/40 left/right.
- Detail strip updates without any extra keypress as cursor moves.
- `[` / `]` cycle kind tabs in left panel. `Tab` / `Shift+Tab` cycle panel focus.
- Status glyphs and kind badges are colored.
- `d/c/b` lifecycle works from both left panel (if Todo selected) and today panel.
- Footer hints are context-sensitive per panel and mode.
- `t` toggles inspector ↔ tasks full-screen.
- Existing detail popup overlay (from 4c/4d) still works on `Enter`.
- Renders without panic at 80 columns. `cargo test` passes.

---

## Phase 4f — Persistent activity log

**Pre-flight check**
- Phase 4e complete. TUI has Activity panel that shows live events but loses history on restart.

**Goal**

Persist every entry change (create / update / delete) as an immutable row in a new `activity` table. On startup the TUI loads the last 100 activity rows so past deletes and edits are visible across restarts. The live subscription continues to append new events on top.

**Scope**
- New `activity` table with migration.
- `Storage::record_activity` + `Storage::list_activity` API.
- `commit_change` helper in the daemon that writes the activity row then publishes subscription notifications.
- New protocol types: `ActivityNotification`, `ListActivityRequest/Response`, `METHOD_LIST_ACTIVITY`, `METHOD_NOTIFY_ACTIVITY`.
- Wire `SubscriptionTopic::RecentActivity` to actually emit `ActivityNotification` frames (it was a stub since Phase 2).
- TUI: replace `push_historical` with `push_notification`; replace the `list entries since today` workaround with `list_activity`.

**Out of scope**
- Transactions wrapping entry write + activity write (daemon-wide tx refactor, future).
- Activity retention / trimming (keeping all rows forever for now).
- Pagination past the initial 100 rows.
- Filtering activity by kind / project in the TUI.

**Implementation steps**

1. **Migration** — create `crates/braint-daemon/src/storage/migrations/0003_activity.sql`:

```sql
CREATE TABLE activity (
  seq           INTEGER PRIMARY KEY AUTOINCREMENT,
  ts_ms         INTEGER NOT NULL,
  change        TEXT NOT NULL,        -- 'created' | 'updated' | 'deleted'
  entry_id      BLOB NOT NULL,
  kind          INTEGER NOT NULL,
  body_preview  TEXT NOT NULL,        -- truncated to 80 chars at write time
  project       TEXT
) STRICT;

CREATE INDEX idx_activity_ts ON activity(ts_ms DESC);
```

Register in `storage/migrations/mod.rs` — the migration runner is table-driven; just append `("0003_activity", include_str!("0003_activity.sql"))`.

`entry_id` is BLOB to match the `entries` table convention (`storage/entry.rs`). No FK — deleted entries must still have activity rows.

2. **Storage API** — add to `storage/mod.rs`:
   - `pub struct ActivityRow { pub seq: i64, pub ts_ms: i64, pub change: EntryChange, pub entry_id: EntryId, pub kind: EntryKind, pub body_preview: String, pub project: Option<String> }`
   - `Storage::record_activity(&mut self, change: EntryChange, entry: &Entry) -> Result<()>` — single INSERT; truncates body to 80 chars.
   - `Storage::list_activity(&self, limit: usize) -> Result<Vec<ActivityRow>>` — `SELECT … ORDER BY seq DESC LIMIT ?`.

3. **Protocol types** — add to `braint-proto/src/method.rs`:
   - `pub const METHOD_LIST_ACTIVITY: &str = "list/activity";`
   - `pub const METHOD_NOTIFY_ACTIVITY: &str = "notify/activity";`
   - `ActivityNotification { seq: i64, ts_ms: i64, change: EntryChange, entry_id: EntryId, kind: EntryKind, body_preview: String, project: Option<String> }`
   - `ListActivityRequest { limit: Option<usize> }` and `ListActivityResponse { rows: Vec<ActivityNotification> }`

4. **Subscription emitter** — add `SubscriptionManager::publish_activity` in `subscription/mod.rs`: iterates subs whose `topic == RecentActivity`, emits `JsonRpcNotification<ActivityNotification>` with method `METHOD_NOTIFY_ACTIVITY`. Existing `publish` (for `Scratch` topic) is unchanged.

5. **`commit_change` helper** — add to `handler/mod.rs` (or `server/state.rs`):
   ```rust
   pub async fn commit_change(state: &DaemonState, change: EntryChange, entry: &Entry) {
       let _ = state.storage.lock().await.record_activity(change, entry);
       state.subs.publish(change, entry).await;
       state.subs.publish_activity(change, entry).await;
   }
   ```
   Replace individual `subs.publish` calls at:
   - `handler/ingest.rs:90` (Created — primary), `:122` (Created — plugin), `:139` (Updated — plugin)
   - `handler/confirm.rs:35` (Created — voice confirm)
   - `handler/mutate.rs:82` (Updated)
   - `handler/crud.rs:141, 188, 220, 269` (Updated), `:317` (Deleted — entry still in scope after `Storage::delete`)

6. **Server route** — add `METHOD_LIST_ACTIVITY` dispatch in `server/connection.rs` (near line 99–121). Calls `state.storage.lock().await.list_activity(req.limit.unwrap_or(100))`.

7. **TUI** — in `braint-cli/src/tui/app.rs`:
   - Drop `ActivityPanel::push_historical`.
   - Add `ActivityPanel::push_notification(&mut self, n: &ActivityNotification)` — formats `+ [kind] preview  ‹id8›` with green/yellow/red color for Created/Updated/Deleted. Insert at index 0 for live events; append (push) for initial load so oldest is at bottom.

8. **TUI event loop** — in `event_loop.rs`:
   - Add a third subscription on `SubscriptionTopic::RecentActivity` (empty `EntryFilter`) that feeds the activity panel via `push_notification`.
   - Replace the `LIST entries since today_start_ms` initial load block with `METHOD_LIST_ACTIVITY` (limit 100); iterate response in forward order (index 0 = oldest), call `push_notification` for each.
   - Remove `today_start_ms` helper (now unused).

**Gotchas**

- **No transaction wrapping**: activity write is a separate `conn.execute` after the entry write. In a crash-between window the entry exists but the activity row is missing. Acceptable at this scale — note it as known limitation.
- **`RecentActivity` topic was a stub**: it has existed in the `SubscriptionTopic` enum since Phase 2 (`method.rs:88`) but `SubscriptionManager::publish` never routed on it. Phase 4f is when it becomes real. Do not confuse it with the `Scratch` topic subscription already used by the TUI.
- **Deleted entry in scope**: `handler/crud.rs` delete path fetches the entry, then deletes the DB row, then broadcasts. `record_activity` must run after `Storage::delete` succeeds but still has the in-memory `Entry` struct — that struct is the only source of kind/body after the row is gone.
- **Activity insert ordering**: `list_activity` returns `ORDER BY seq DESC` (newest first). The TUI initial load must reverse-iterate (or collect and reverse) so oldest rows land at the bottom of the panel and newest at the top, matching the live-event insert-at-0 behavior.

**Definition of done**
- `cargo test --workspace` passes, including new unit tests for `record_activity`/`list_activity` and the `RecentActivity` subscription emitter.
- Start daemon, create + update + delete entries in TUI — all three appear in Activity panel with correct `+`/`~`/`-` indicator and color.
- Quit TUI, reopen — previous session's deleted entries are visible in the Activity panel.
- `sqlite3 ~/.local/share/braint/braint.db "SELECT seq, change, body_preview FROM activity ORDER BY seq DESC LIMIT 20"` shows rows.

---

## Phase 4g — TUI animations & effects

**Pre-flight check**
- Phase 4e (TUI redesign) complete.
- `tachyonfx = "0.25"` in workspace `Cargo.toml` and `crates/braint-cli/Cargo.toml`.

**Goal**

Add `tachyonfx` shader-like visual effects to the ratatui TUI for polish and feedback.

**Effects catalogue**

| Effect | Trigger | Duration | Rate |
|--------|---------|----------|------|
| Border glow (hsl ping-pong) | On focus enter | Continuous | 10 fps |
| Title pulse (fade-to accent) | On focus enter | ~300 ms | 30 fps |
| Overlay reveal (evolve-into Shaded) | On detail/help open | 350 ms | 30 fps |
| Tab change (dissolve + coalesce) | On tab cycle | 200 ms | 30 fps |
| List select (dissolve + coalesce) | On j/k nav, 60 ms debounce | 130 ms | 30 fps |

**Architecture**

- `crates/braint-cli/src/tui/effects.rs`: `EffectKind` enum, `ActiveEffect`, `EffectManager` (push, push_list_select with debounce, process_all), effect constructor functions (`border_glow_effect`, `overlay_open_effect`, `title_pulse_effect`, `tab_change_effect`, `list_select_effect`).
- `app.rs`: `App` gains `effects: EffectManager`, `pending_effects: Vec<EffectKind>`, `last_frame: Instant`. `render()` computes elapsed and calls `process_all` on the final buffer. Each render sub-function calls `materialize_pane_effects()` after rendering the block.
- `event_loop.rs`: Single 33 ms interval. Adaptive redraw: short effects → every tick (30 fps), border glow → every 3rd tick (10 fps), daemon down → every 5th tick (6 fps), idle → skip. Effect triggers inserted at key events (focus change, overlay open, tab cycle, list nav).
- `theme.rs`: `Theme` gains `glow_hi` and `glow_lo` fields for future per-theme glow colors.

**Pending-effects materialization flow**

1. Key event fires → push to `app.pending_effects`.
2. Next `render()` call → each panel sub-fn calls `materialize_pane_effects(area, focused)`.
3. Helper checks `pending_effects` for matching kinds, builds concrete `Effect` with known `Rect`, pushes to `EffectManager`, removes from pending list.
4. `process_all` called once per frame at end of `render()`.

**Verification steps**

- `cargo build -p braint-cli` — zero errors, zero warnings.
- `cargo test -p braint-cli` — all tests pass.
- Run TUI: press `Ctrl+l` → border glow visible on Today panel.
- Press `?` → help overlay fades in via evolve-into.
- Press `Tab` in left panel → tab row briefly dissolves/coalesces.
- Press `j`/`k` → subtle dissolve on selected row.

---

## Phase 4h — TUI polish: status auto-clear, Capture removal, Tasks panel, global filter

**Pre-flight check**
- Phase 4g (TUI animations & effects) complete.
- All tests green before starting.

**Goal**

Six targeted improvements to the TUI and data model:
1. Status bar messages auto-clear after 3 seconds.
2. `EntryKind::Capture` removed — all existing capture entries migrated to `idea` via SQL migration.
3. Tasks panel replaces the old "Today" panel; the full-screen Tasks view is removed.
4. Panel-local search bar renders inside the panel (not the footer).
5. Global filter (`*` key) filters both panels simultaneously.
6. Tag visual distinction: principal tags get secondary background, free tags get DarkGray.

**Changes by area**

*Status auto-clear*
- `App` gains `status_expires: Option<Instant>`. `set_status(msg)` sets the message and an expiry 3 s from now. `tick_status()` clears when expired. Called in the 33 ms tick.
- All `app.status = "..."` assignments replaced with `app.set_status("...")`.

*EntryKind::Capture removal*
- `braint-proto`: enum loses `Capture` variant.
- `braint-core`: parser maps `"capture"` verb to `EntryKind::Idea`.
- `braint-daemon/storage/entry.rs`: `decode_kind` maps `"capture"` → `Idea`; `encode_kind` has no Capture arm.
- `braint-daemon/storage/mod.rs`: `.unwrap_or(EntryKind::Idea)` fallback.
- `braint-daemon/handler/crud.rs`: `"capture"` in `parse_kind` → `Idea`; error message updated.
- `braint-daemon/handler/ingest.rs`: `Noop` response uses `Idea`.
- `braint-plugin-hello`: plugin creates `Idea` entries.
- Migration `0004_remove_capture.sql`: `UPDATE entries SET kind = 'idea' WHERE kind = 'capture'`.
- All TUI, CLI, and test files: `EntryKind::Capture` references removed or mapped to `Idea`.

*Tasks panel replaces Today*
- `AppView::Tasks` removed; only `AppView::Inspector` remains.
- `DateFilter` enum added: `Today` (default) / `All`. `TasksPanel` gains `date_filter`, `panel_state`, `panel_entries(date_filter)`, `panel_selected_entry()`, `nav_next_panel()`, `nav_prev_panel()`.
- `render_today_panel` renamed to `render_tasks_panel`; title shows status and date filter labels. `s` key cycles status, `w` key cycles date filter.
- `render_tasks_fullscreen` removed. `t` key removed.

*Panel-local search*
- In `render_footer`: `Mode::Search` no longer shows in footer — search bar renders inside the left panel (below tabs row) or tasks panel (below filter hint).

*Global filter*
- `Mode::GlobalFilter` added. `App.global_filter: String` field.
- `*` key enters GlobalFilter mode; Enter commits, Esc clears and exits.
- Applied as additional body substring filter in both left panel and tasks panel.
- Displayed in topbar when non-empty; shown in footer when in GlobalFilter mode.

**Gotchas**
- `set_status` uses `Instant::now()` which is monotonic; do not use `SystemTime`.
- The `panel_entries` method borrows `self.entries` immutably; do not hold the borrow while also mutating `panel_state`. Always collect into a `Vec` first.
- Tab 1 in the left panel now filters `Idea` (previously filtered `Capture`). Tab counts updated to use `Idea` for the second tab.

**Definition of done**
- `cargo build --workspace` — zero errors.
- `cargo test --workspace` — all tests pass (104+).
- Status messages disappear after 3 seconds in the TUI.
- `capture <text>` CLI command stores as an idea (kind = idea).
- Tasks panel shows `[s] open  [w] today` filter hint; `s` and `w` cycle filters.
- `*` key opens global filter; both panels filter by body substring.

---

## Phase 5 — Markdown files + notes plugin

**Pre-flight check**
- Phases 4a and 4b complete. Plugin model proven.
- Decided: the markdown root directory (`~/Documents/<name>/` or `~/<name>-notes/` — under `$HOME` so users can find it; configurable).
- Decided: filename convention (`<id-prefix>-<slug>.md`, with frontmatter for metadata).

**Steps in order**
1. **`storage` per-entry write lock**: implement the serialization model from the tech doc. A `Mutex<()>` or single-threaded actor per entry ID. All writes (from plugins, from the file watcher) acquire the lock before applying. This eliminates the SQLite-vs-frontmatter race.
2. **`storage` file manager**: `promote_to_file(entry)` writes a markdown file with YAML frontmatter + body. `demote_to_row(entry)` is the reverse (only for tiny bodies). Add `body_path` column to `entries`. Both operations go through the per-entry lock.
3. **Frontmatter spec**: YAML with `id`, `kind`, `project`, `principal_tags`, `free_tags`, `created_at`. The daemon writes it; the user can edit it; the daemon re-reads it on file change.
4. **`notify` integration**: watch the markdown root recursively. On `Modify`, debounce 200ms, acquire the entry's write lock, parse frontmatter, update SQLite metadata. Ignore swap files (`.swp`, `~`, `.*`).
5. **`plugins/notes` crate**: `note <body>` creates an entry of kind `Note`, always file-backed. `notes list` returns recent notes.
6. **CLI**: `notes edit <id>` resolves the file path, suspends, opens `$EDITOR`. Returns cleanly.
7. **TUI**: `Notes` view (key `n`). Pressing enter on a note opens `$EDITOR` (TUI suspends, restores on exit).
8. **Frontmatter conflict policy**: when the file is edited externally, SQLite re-reads the frontmatter. If the user changes `project:` in frontmatter, that overrides what's in SQLite. The file is the user-facing surface; SQLite is the cache.

**Architecture notes**
- The promotion threshold is intentionally soft. Notes always promote; ideas never promote unless the body exceeds some heuristic length; tasks promote when the user runs breakdown. Encode this per-plugin.
- The file format is "human-first": frontmatter at top, markdown below. A user opening one of these files in nvim should see something sensible without daemon mediation.
- File path resolution is a daemon concern. Plugins don't construct paths; they ask the daemon for a path given an entry.
- **Per-entry write lock is the contract.** Any code path that mutates an entry — plugin handler, file-watcher reaction, future sync replay — goes through it. Document this loudly in the storage crate.

**Gotchas**
- `notify` fires multiple events for one save (atomic rename pattern: create temp → write → rename). Debounce: ignore events for the same file within 200ms.
- Editor swap files. nvim creates `.<filename>.swp` while open. Filter these out in the `notify` handler.
- Symlinks. If the markdown root is a symlink (some users will set this up for Syncthing), `notify` may or may not follow it. Test both ways and document.
- `$EDITOR` not set. Default to `vi`. Don't crash; just open something.
- TUI suspension and restoration. `crossterm` has the dance: leave alternate screen + disable raw mode → spawn editor → wait → enter alternate screen + enable raw mode. If anywhere in this fails, the terminal breaks. Wrap in a guard.
- Lock contention. The per-entry lock is fine-grained (one per entry, not one global) so contention is minimal. But if a plugin holds a write lock during a long operation (LLM call, network fetch), other writes for that entry queue. Plugins should acquire late, hold briefly.

**Tips**
- Look at how Obsidian formats frontmatter — match it closely. Users may want to point Obsidian at the markdown root, and matching conventions makes that frictionless.
- Don't try to be smart about merging external edits with daemon-pending writes. Single-device, last-write-wins on file changes. Multi-device sync handles this in v2.
- Test the file watcher on the actual file systems users will hit: ext4, APFS, Btrfs (your CachyOS setup uses this). Each has slightly different fsync semantics.

**Definition of done**
- Note creation produces a markdown file with frontmatter. Editing the file via nvim updates SQLite. TUI notes view lists and opens files. No swap-file false positives.

---

## Phase 6 — Focus, breakdown, triage

**Pre-flight check**
- Phase 5 complete. Files round-trip cleanly.
- Spec out the breakdown flow on paper first: what the prompts say, how steps are validated, when promotion to project is offered.

**Steps in order**
1. **`plugins/focus`**: tiny state machine. `focus <project>` sets state, emits `focus.changed`. `unfocus` clears. State is one row in a plugin-state table.
2. **`core::focus_filter`**: a function that takes a query and current focus, returns a refined query. All "list X" queries route through this. Honors `scope:always`.
3. **`plugins/breakdown`**: a multi-turn JSON-RPC conversation. The plugin sends `Prompt { question, expected: StepText | StepCount }` requests to the *client* (TUI or CLI). The client renders a prompt, sends back the answer. The plugin validates and continues or finishes.
4. **Breakdown structure enforcement**: 3–5 steps required. Steps must be under ~80 characters (forcing concrete phrasing). If the user inputs more than 5, offer "this looks like a project — promote?".
5. **Breakdown output**: append a markdown checklist to the task's body. If the task was a row, promote it to a file first.
6. **`plugins/triage`**: iterates scratch entries. For each, prompts: assign project, set type, optional `when:today`. State held in plugin memory (resumable across sessions via a "next pending entry" SQL query).
7. **TUI: focus indicator** in header (visible from all views). Update on `focus.changed` events.
8. **TUI: breakdown modal**. Triggered by `b` on a selected task. Full-screen overlay with step prompts. Esc cancels mid-flow.
9. **TUI: triage modal**. Triggered by `T` from scratch panel. Full-screen overlay cycling entries. Quit/resume.
10. **Edge cases**: focus set when the focused project doesn't exist anymore (allow it — the project is just a string tag). `scope:always` items with no project (allowed).

**Architecture notes**
- The "multi-turn JSON-RPC conversation" is just regular request/response with the *plugin* initiating requests *to the client*. This requires bidirectional JSON-RPC, which the protocol supports natively (the client also acts as a server for prompt requests).
- The TUI's modal overlay is just another rendering mode in the `App` state. Toggle a flag, change what gets rendered, redirect keystrokes.
- Triage idempotency: the "next pending entry" query is `SELECT * FROM entries WHERE project IS NULL AND kind = 'Idea' ORDER BY created_at LIMIT 1`. Quitting and resuming just runs the same query.

**Gotchas**
- Breakdown step validation can feel hostile if too strict. Tune thresholds (length, count) on yourself first. If you're rejecting your own real steps, the rules are wrong.
- Bidirectional JSON-RPC means request IDs need to be unique across both directions. Easy fix: client uses negative IDs, server uses positive. Document the convention.
- TUI modal nesting (breakdown inside triage? — no, don't allow this). Make modal flows mutually exclusive.
- The focus filter shouldn't filter the action log (you want to see all activity). Make sure `scope:always` is recognized but also that *certain entry kinds* like `ActionLog` are exempt by default.

**Tips**
- Breakdown is the project's signature feature. Spend extra time on the prompt copy. "What does done look like?" is better than "Define completion criteria."
- Triage in the TUI should support keyboard-only flow: number keys for common projects, slash for "type a new project name."
- Test breakdown on a real task of yours during development. If it doesn't help you finish that task, the design is off.

**Definition of done**
- Focus works across all views. Breakdown produces a markdown checklist with concrete steps. Triage cycles scratch and assigns. `scope:always` items pierce focus. All flows have keyboard-only interactions in the TUI.

---

## Phase 7 — Event bus, jobs, hooks

**Pre-flight check**
- Phases 0–6 complete.
- Decided: event topic naming convention (`<plugin>.<noun>.<verb>`, e.g. `tasks.entry.completed`).
- Decided: cron-syntax-lite grammar for job schedules (don't use real cron — use simpler human phrases).
- **Read the tech doc's "Event bus: causality, idempotency, recursion guards" section before starting.** It locks in design constraints (causality metadata on every event, recursion depth cap, idempotency keys per hook) that must be built in *from the start*, not bolted on.

**Steps in order**
1. **Event envelope with causality**: in `proto`, define `Event { event_id, parent_event_id, origin, chain_id, chain_depth, topic, payload, emitted_at, emitted_by_plugin }`. Every published event carries this whole envelope.
2. **Event bus**: in-process pub/sub. `publish(event)` synchronously evaluates pattern matchers and pushes to subscriber channels. Subscribers are `(topic_pattern, channel)`. Pattern matching: glob-style (`tasks.*`, `*.created`).
3. **Recursion guard**: when a hook publishes an event, the new event inherits `chain_id` from the triggering event and increments `chain_depth`. If `chain_depth > 5`, drop the event with a logged error. Configurable cap.
4. **Plugin events**: extend the plugin manifest to declare `subscribes_to: [topic_patterns]` and `hooks: [{on_event, verb, idempotency_key}]`. The plugin manager forwards matching events over JSON-RPC. The plugin SDK fills in causality metadata automatically when a hook handler publishes events.
5. **Hook idempotency**: each hook entry in the manifest declares an `idempotency_key` expression (a derivation from event fields, e.g. `"task-done-{event.payload.task_id}"`). Before firing, the daemon checks an in-memory map `(hook_id, idempotency_key) -> last_fired_at`. If matched within the configurable dedup window (default 60s), skip the fire. Default: no idempotency key means fire every time.
6. **Action log**: subscribes to `*`, writes every event into `action_log` table with the full envelope (causality columns included). Backed by an unbounded channel — the log must never drop events. Schema: indexes on `(emitted_at, topic)`, `chain_id`, `parent_event_id` for tracing.
7. **Job scheduler**: `jobs` table with `next_fire_at` column. A background tokio task wakes on the soonest job, fires it (sends a JSON-RPC method to the owning plugin with a fresh causality envelope — origin is the job ID), updates `next_fire_at`.
8. **Schedule grammar**: parse "every 5 minutes", "daily at 23:00", "every Monday", "every hour at :30". Keep it small.
9. **Catch-up policy**: on daemon startup, jobs whose `next_fire_at` was missed during downtime fire *once* (catch-up), then resume the schedule. Configurable per job (some jobs explicitly want skip-on-miss).
10. **`plugins/daily-log`**: subscribes to `*`, accumulates an in-memory bucket per day, fires a scheduled job at user-configured time (e.g. 23:00) that writes the markdown summary. The hook is idempotent (key: `"daily-log-{event.payload.date}"`) so it can't double-fire even if the schedule glitches.
11. **TUI: Events panel** (key `e`). Subscribes to `*`, renders a live tail. Each event shows `chain_id` and depth for traceability.
12. **TUI: Trace view** (post-MVP nice-to-have, not required): given a `chain_id`, show the whole causal chain. Defer if tight on time.
13. **Job persistence**: jobs survive daemon restarts. On startup, the scheduler reads pending jobs and resumes.

**Architecture notes**
- The bus is in-process and synchronous in the *publishing* path (publish returns when all matchers are evaluated). Delivery to subscribers (via channels) is async — slow subscribers don't block publishers.
- Most events are fire-and-forget. If a subscriber's channel is full, drop with a log warning. Exception: the action log uses an unbounded channel — it must never drop, because losing log entries means losing audit/replay capability.
- Hooks vs jobs: a hook is "when event happens, run this." A job is "at time T, run this." Unified dispatch path — both invoke a plugin verb. Difference is the trigger and the causality envelope (jobs get `origin = job:<id>`, hooks get `origin = hook:<id>`, `parent_event_id = <triggering event>`).
- The causality fields are five extra columns and an in-memory dedup table. Cheap. Pays for itself the first time you debug a "why did this fire twice" bug.

**Gotchas**
- **Synchronous fan-out latency** if many subscribers. Mitigation: bounded channels with `try_send`. The publish call returns quickly even with hundreds of subscribers.
- **Clock drift** on scheduled jobs. Catch-up vs skip policy needs to be a per-job config field, not a global one. Some jobs (daily-log) want catch-up; others (every-5-minutes fetch) want skip.
- **Action log size.** Will be your biggest table. Index `(emitted_at, topic)` minimum. Add `chain_id` and `parent_event_id` indexes for trace queries. Consider rotation/pruning post-MVP.
- **Hook recursion without the guard.** Without the depth cap, "task done → daily-log update → emits update event → hook fires → publishes → triggers another hook" goes infinite. The cap is non-negotiable.
- **Idempotency key derivation errors.** If a plugin author writes a buggy idempotency expression, hooks could either never deduplicate or always deduplicate. Validate at manifest-load time that the expression parses; fail loud.

**Tips**
- The event bus is the single most reusable piece of the architecture. Spend the time on a clean API; you'll lean on it for everything.
- For the daily-log plugin's first version, just dump every event of the day as bullet points. Refine later. The point is the loop is closed: events → log → daily summary.
- Build the eww follow-on as a 2-hour project after the bus works. It validates that streaming subscriptions from outside the workspace work as advertised.
- Add a `<name>-cli trace <chain_id>` command that prints the whole chain from the action log. Indispensable for debugging hook cascades. Cheap to add.

**Definition of done**
- Plugins receive events they subscribe to. Events carry causality metadata. Hooks fire on events with idempotency. Recursion depth is capped. Jobs fire on schedule with catch-up policy. Daily-log produces a real markdown summary at end of day. TUI events panel shows live activity. CLI trace command works.

---

## Phase 8 — Search + crypto plugin

**Pre-flight check**
- Phases 0–7 complete.
- Decided: FTS5 vs. a Rust-side fuzzy matcher. FTS5 for now (built into SQLite, fast, no extra dep).

**Steps in order**
1. **FTS5 setup**: an FTS5 virtual table mirroring the `entries` body. Triggers on insert/update/delete in `entries` keep it in sync.
2. **`plugins/search`**: `find <query>` verb. Parses the query for filter syntax (`project:`, `type:`, etc.), passes the rest to FTS5. Returns ranked results.
3. **`cli`**: `find <query>` and `find --json`. The JSON output is NDJSON, one result per line, sorted by FTS rank.
4. **`cli`**: `<name>-cli search rebuild` command — drops the FTS5 index, disables triggers, bulk re-inserts from `entries`, re-enables triggers. Needed for the future sync v2 bulk-write scenario; shipping it now means it exists when needed. Even single-device users may want it after a crash.
5. **TUI: Search panel** (`/` from anywhere). Live filter as you type — debounce 50ms, query on every input, render results. Filter chips above the input show active filters.
6. **`plugins/crypto`**: config in `~/.config/<name>/plugins/crypto.toml` listing asset/symbol/threshold. A scheduled job (every minute) hits a free price API, stores readings as entries of kind `PriceReading`. A hook on `crypto.price.received` checks thresholds and emits notifications.
7. **Example eww widget**: an eww config that subscribes to `crypto.*` events via `<name>-cli watch --topic crypto.* --json` and renders the latest price for a configured asset. Lives in `examples/widgets/eww-crypto/`.

**Architecture notes**
- FTS5 doesn't natively do fuzzy matching. For typo tolerance you'd need to layer something (e.g. trigram index, or `tantivy`). For MVP, exact-substring search is enough.
- Crypto plugin is the *example of a feed plugin*. Document it well — it's what plugin authors will copy as a template.
- The eww widget is a *renderer*, not a client. It receives NDJSON from the CLI's subscription path. Eww has a `listen` source type designed for exactly this.

**Gotchas**
- FTS5 triggers fire on every insert/update. Bulk inserts during sync (post-MVP) will be slow. Disable triggers, bulk insert, rebuild FTS. Note in code for future-you.
- The free price API will rate-limit. Cache aggressively; respect 429s. Document expected request rate in the config.
- Eww's listen source spawns a subprocess and reads its stdout forever. If the daemon restarts, eww doesn't reconnect. Document the limitation; consider an eww wrapper script that respawns.

**Tips**
- The TUI search experience can be the killer feature. Get this *fast* — sub-50ms from keystroke to rendered results. People will use it more than they expect.
- Crypto plugin's API choice: CoinGecko's free tier is generous and doesn't require an API key. Start there.
- The eww widget should look minimal — a single number with a delta. Resist the urge to add charts in MVP.

**Definition of done**
- TUI search is live, fast, filterable. CLI `find` works. Crypto plugin fetches and stores prices, fires threshold notifications. Eww widget shows live price on a monitor.

---

## Phase 9 — Inbound MCP

**Pre-flight check**
- Phases 0–8 complete.
- `rmcp` version pinned and reviewed.
- Decided: which AI agent is the documented Route B default (probably `opencode` — open source, MCP-capable, terminal-friendly).

**Steps in order**
1. Add `rmcp` to `daemon` dependencies. Build a `McpServer` module that translates the daemon's verbs into MCP tools and the daemon's query API into MCP resources.
2. **Shared query layer between MCP and TUI**: the TUI's subscriptions and the MCP tools call the *same* internal query functions. The `today_panel_query()`, `scratch_query()`, etc. live in `core` (or a `queries` module) and have a single canonical shape. MCP tools wrap them with MCP-specific metadata; TUI panels wrap them with rendering. Both produce identical data.
3. Tool mapping: each verb becomes a tool. Tool name = verb name. Tool description = a sentence about what it does. Input schema = the verb's expected arguments, generated from the `proto` types.
4. Resource mapping: read-only queries (list projects, get current focus, list recent entries, list scratch) become MCP resources with stable URIs (`<daemon>:projects`, `<daemon>:focus`, etc.). These wrap the same query functions the TUI uses.
5. Streamable HTTP server: `rmcp` provides this. Bind to `127.0.0.1` on a configurable port. Gate the whole MCP feature behind a config flag (off by default).
6. Documentation: an MCP config file for Claude Code and one for opencode pointing at the daemon. Include in `examples/mcp/`.
7. Route B Voxtype wrapper: `voxtype-to-opencode.sh` script that pipes the transcript through opencode with the daemon's MCP config attached. Drop in `examples/voxtype-route-b/`.
8. Hyprland keybind example: `Super+Shift+V` triggers Route B; `Super+V` (from phase 3) triggers Route A.
9. **Trust validation test**: open the TUI's Today panel. Ask Claude Code (via MCP) "what tasks do I have today?". The list must match exactly. Make this a documented manual test, then automate it.
10. Integration tests: spin up the daemon with MCP enabled, connect a mock MCP client, list tools, call a tool, assert the side effect.

**Architecture notes**
- MCP tools are *one-shot RPCs* from the protocol's perspective. The daemon implements each by dispatching to the same verb handlers the CLI uses. No new logic.
- **MCP tools and TUI subscriptions share data shape.** Both go through the same query functions in `core`. If an agent shows you a different list than your TUI does, trust dies fast.
- Resources can be subscribed to in MCP, but we defer this (one-shot reads only for MVP). The agent re-reads when it needs fresh state.
- The MCP server runs *inside* the daemon process — it's another tokio task, not a separate process. Shutdown coordinates with the daemon's overall shutdown.

**Gotchas**
- `rmcp` evolves. Pin a specific version and *don't* track main. Spec updates are easier to absorb on a controlled cadence.
- Tool descriptions matter — they're what the LLM sees when deciding which tool to call. Write them carefully. "Add a todo" is worse than "Add a new todo item to a project, with optional priority and due date."
- Localhost binding: even though it's localhost, anyone on the machine can connect. If the user runs an untrusted process, it could call daemon tools. For a single-user system this is fine; document the caveat.
- Tailscale MCP later: when remote agents connect over Tailscale, identity becomes a real concern. The Streamable HTTP transport supports auth headers; defer to a future phase.
- **Query divergence between MCP and TUI** is the subtle failure mode. If you add a new query path that only one of them uses, you create the kind of contradiction that breaks user trust. Discipline: every new query is a function in `core`; both surfaces wrap it.

**Tips**
- For the demo, use Claude Code or opencode with the MCP config. Ask "what tasks do I have?" — the agent will discover the tool and call it. Magical when it works.
- Route B is where the LLM cost (or local model latency) becomes user-visible. Document expectations clearly: Route A is instant, Route B takes a second or two.
- The "tool description" is the most important piece of LLM context. Iterate on these descriptions by testing real natural-language inputs and seeing if the right tool gets called.

**Definition of done**
- Claude Code (or opencode) connects to the daemon's MCP endpoint and can call every verb as a tool. Route B voice wrapper works end-to-end. Documentation is enough that a friend can wire it up.

---

## Phase 10 — Polish, docs, release

**Pre-flight check**
- Phases 0–9 complete.
- The MVP success criteria from the MVP doc all hold for *you*, the user, after a week of dogfooding.

**Steps in order**
1. **Defaults audit**: every config option's default. Are they sensible for a new user? Document the defaults explicitly in a "config reference" doc.
2. **First-run experience**: when the daemon starts for the first time, create the config dir, the markdown root, an empty SQLite db, and emit a friendly welcome event. The user opens the TUI and sees a hint: "Hit Super+V to capture an idea, or type :help here."
3. **Installation**:
   - Cargo install path: `cargo install <name>` from a published crate or a git ref.
   - AUR package: `<name>-bin` for Arch users. Update CachyOS-friendliness.
   - Homebrew tap on macOS (deferrable to v0.2 if time-constrained).
   - Systemd user unit shipped as an example for Linux autostart.
4. **Documentation**:
   - README with quickstart (install, capture your first idea, open TUI).
   - `docs/plugin-author-guide.md` showing how to write a plugin from scratch.
   - `docs/mcp-integration.md` showing Claude Code / opencode setup.
   - `docs/architecture.md` distilling the tech doc for contributors.
5. **License**: MIT/Apache-2.0 dual. Add `LICENSE-MIT` and `LICENSE-APACHE`. Update `Cargo.toml` license fields.
6. **Naming**: lock the project name. Update all crate prefixes, socket paths, config paths. (If you've been using a placeholder, this is the last chance to swap.)
7. **Versioning**: tag `v0.1.0`. Future tags follow SemVer; pre-1.0 means breaking changes are allowed.
8. **Release notes**: a short narrative of what shipped, what's known-incomplete, what's coming next.

**Gotchas**
- Naming changes are surprisingly invasive: socket paths, config paths, crate names, binary names, branding everywhere. Do this in one PR and grep everything.
- Installation from `cargo install` requires all dependencies to be on crates.io. If you depend on a git ref of anything, that breaks `cargo install`. Audit dependencies.
- macOS Gatekeeper will complain about unsigned binaries. Document the workaround (`xattr -d com.apple.quarantine`) or accept that v0.1 is "you build from source" on macOS.

**Tips**
- The quickstart in the README should take a fresh user under 10 minutes from `git clone` (or `cargo install`) to "I captured my first idea." Time yourself.
- Release without fanfare. v0.1 is "it works for me, and the architecture is clean enough that a contributor could try." Save the launch post for v0.5 when there's real user feedback baked in.
- Open issues for everything in the post-MVP roadmap from the build plan. Lets contributors see what's wanted.

**Definition of done**
- Anyone with a Linux machine can install the daemon, follow the quickstart, and capture their first idea within 10 minutes. The MVP success criteria all hold. v0.1.0 tagged and announced.

---

## Working tips that apply to every phase

- **Commit often, on green only.** Each commit should leave `cargo build && cargo test` passing. Use a `pre-commit` hook to enforce this if necessary.
- **Write the test before the feature.** Especially for `core` logic — parsers, filters, state machines. Easier to know when you're done.
- **Open a "Decisions" doc.** Every time you make a tech choice mid-build that wasn't in the tech doc, log it there with a one-line rationale. Future-you and contributors will need this.
- **Keep the demos working.** As you add phases, the earlier demos may break. Have a `just demo <phase>` recipe that runs each phase's demo as a smoke test. Run before any commit.
- **Don't refactor backward.** If phase 6 reveals that phase 4a's architecture was wrong, write down the lesson and keep moving. Refactor at the *end* of phase 10 if at all. Pre-MVP refactors eat months.
- **Resist scope creep per phase.** If a phase is taking 2x its estimate, ship the partial version and move the missing bits to the next phase. Never let a phase block the whole pipeline.
