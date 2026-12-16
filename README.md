# braint — Personal Brain Daemon

> **Status: 0.2 redesign in progress (alpha)** — migrating from the 0.1 UDS prototype to the 0.2 sync-ready `axum` + MCP + multi-device architecture (targeting `1.0` for the first stable release).

A lightweight personal daemon written in Rust that hosts your **projects**, **ideas**, **tasks**, **quick notes**, and **links to project documents** — offline-first, single-user, synced across your own devices, and open to AI agents via an embedded **MCP server**.

## Documentation

| Document | Purpose |
|---|---|
| [docs/IDEA.md](docs/IDEA.md) | 60-second overview of the vision, core loop, and principles |
| [docs/PRODUCT.md](docs/PRODUCT.md) | Capabilities, data model, simplified CLI/verbs, and real-world scenarios |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Technical design: crates, `axum` + MCP, SQLite sync schema, Document Providers, Mobile offline peer |
| [docs/PLAN.md](docs/PLAN.md) | Phased 0.2 refactor & build plan (including TUI overhaul and 0.1 fixes) |

## Target Architecture at a Glance

- **Host Daemon (`braintd`)** — `tokio` + `axum` serving REST/WebSocket, embedded MCP (`/mcp` via `rmcp`), peer sync (`/sync/v1`), recurring scheduler, Document Providers (`local_fs` / `s3`), and host subprocess plugins.
- **Storage & Sync (`braint-storage`, `braint-sync`)** — Standalone SQLite (WAL + FTS5) + pure-Rust HLC op-log sync, reusable by both host daemons and the offline mobile app.
- **Clients** — Simplified CLI + redesigned `ratatui` TUI (`braint`), and cross-platform `Dioxus` app (Desktop, Web, and offline-capable Mobile).

## License

MIT / Apache-2.0 dual license.
