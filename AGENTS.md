# Agent Guide — braint (0.2)

This file tells coding agents (including Antigravity CLI) how to orient themselves in `braint` and which docs to load before making changes.

## Documentation Map

| File | When to load |
|---|---|
| `docs/IDEA.md` | Quick 60-second orientation on the core vision and principles. |
| `docs/PRODUCT.md` | **Always load first** for any feature, CLI/TUI UX, or scope question. |
| `docs/ARCHITECTURE.md` | **Always load before writing or refactoring code.** Defines crate boundaries, SQLite sync schema, HLC rules, `axum`/MCP routes, Document Providers, and host vs. mobile boundaries. |
| `docs/PLAN.md` | **Load when executing phases (0–7)** or checking what to port, refactor, or build next. |

## Project Structure (0.2 Target)

```text
braint/
├── docs/
│   ├── IDEA.md
│   ├── PRODUCT.md
│   ├── ARCHITECTURE.md
│   └── PLAN.md
├── crates/
│   ├── braint-proto/       # Wire DTOs, IDs, Hlc, SyncOp, shared framing (no I/O, no async)
│   ├── braint-core/        # Pure domain logic: AtomicU64 HLC, verb parser, CRDT merge, recurrence (no tokio, no SQLite)
│   ├── braint-storage/     # SQLite (WAL + FTS5), migrations, writer actor thread, sync_ops (reusable on mobile)
│   ├── braint-sync/        # Peer watermarks, push/pull op exchange, hybrid sync engine
│   ├── braint-api/         # Typed async HTTP/WS client for CLI, TUI, Desktop/Web Dioxus
│   ├── braint-daemon/      # Host binary (braintd): axum, /mcp (rmcp), plugins, scheduler, doc providers
│   ├── braint-plugin-sdk/  # Subprocess plugin builder (--manifest, stdio JSON-RPC)
│   ├── braint-cli/         # Terminal binary (braint): simplified CLI + redesigned ratatui TUI
│   └── braint-app/         # Dioxus GUI (Desktop/Web via braint-api; Mobile via embedded storage+sync)
└── AGENTS.md
```

## Non-Negotiable Rules

1. **Strict dependency direction:** `braint-core` must never depend on `tokio`, `rusqlite`, or `axum`. `braint-storage` and `braint-sync` must never depend on `braint-daemon`.
2. **Typed APIs everywhere:** Never serialize UI/client actions into fake verb text strings to send through `/api/v1/ingest`.
3. **Sync-ready writes:** Every local mutation in `braint-storage` must commit state + `search_fts` + `activity_log` + `sync_ops` inside **one SQLite transaction**, using soft-delete tombstones (`deleted_hlc`) instead of hard `DELETE`.
4. **Error handling:** Use `thiserror` in library crates (no `.unwrap()`/`.expect()` outside tests or documented invariants); use `anyhow` only at binary entrypoints (`braintd`, `braint`).
5. **Voice is external:** Do not add STT, `Source::Voice`, or pending-confirmation plumbing to core. Voice apps connect via `/mcp` or HTTP.
6. **Verify every phase:** Before completing any phase from `docs/PLAN.md`, run:
   ```bash
   cargo build --workspace
   cargo test --workspace
   cargo clippy --workspace -- -D warnings
   cargo fmt -- --check
   ```
