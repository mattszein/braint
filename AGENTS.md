# Agent Guide — braint

This file tells coding agents how to orient themselves in this project and which docs to load.

## Always Load

| File | Why |
|------|-----|
| `docs/PRODUCT.md` | Product vision, feature matrix (built vs planned), key design decisions, success criteria. Load this first on every task. |

## Load On Demand

| File | When to load |
|------|-------------|
| `docs/ARCHITECTURE.md` | **Before writing or modifying code.** Crate layouts, naming conventions, async boundaries, error handling strategy, established patterns from completed phases. Also load when reviewing/refactoring existing code. |
| `docs/ROADMAP.md` | **When planning, scoping, or estimating work.** Shows completed phases (0–4f) and upcoming phases (5–10). Use to answer "what's next?" and "what's in scope?". |
| `docs/PHASES.md` | **When you need the one-line summary of a specific phase.** This is an index — for deep phase implementation details, look for `docs/phases/phase-{N}.md` (created by the human, not the agent). |

## Loading Rules

1. **Start with `PRODUCT.md` on every task.** It gives you the product context you need to make decisions that align with the vision.
2. **Don't load `ARCHITECTURE.md` for product-level discussions.** If the user is talking about features, UX, or scope, `PRODUCT.md` + `ROADMAP.md` are enough.
3. **Always load `ARCHITECTURE.md` before writing code.** It contains conventions that prevent rework (naming, crate boundaries, error handling, async rules, established patterns).
4. **Load `ROADMAP.md` when the user asks about progress, priorities, or what's next.** Don't load it for a simple bugfix in existing code.
5. **Phase detail files (`docs/phases/phase-{N}.md`) are human-written implementation guides.** Load them only when explicitly working on that phase. Do not create or modify them.

## Project Structure (at a glance)

```
braint/
├── docs/
│   ├── PRODUCT.md          ← always load
│   ├── ARCHITECTURE.md     ← load before coding
│   ├── ROADMAP.md          ← load for planning
│   ├── PHASES.md           ← load for phase reference
│   └── phases/             ← human-written phase detail files
├── crates/
│   ├── braint-proto/       # wire types, no logic
│   ├── braint-core/        # pure business logic, sync, no tokio
│   ├── braint-client/      # IPC client, async
│   ├── braint-daemon/      # runtime, async, owns SQLite + socket
│   ├── braint-cli/         # binary: one-shot CLI + TUI
│   └── braint-plugin-sdk/  # plugin author helpers
└── AGENTS.md               # this file
```

## Quick Context

- **Language:** Rust, tokio async
- **Database:** rusqlite (bundled), WAL mode
- **IPC:** JSON-RPC 2.0 over local sockets (interprocess)
- **TUI:** ratatui + crossterm
- **Current phase:** 4 complete (TUI redesign, activity log, plugin infra). Phase 5 upcoming (markdown files + notes plugin).
- **Architecture principle:** Domain pure, I/O at edges. `core` has no SQLite, no sockets, no tokio.

## What Not to Do

- Don't load all 4 docs for every task. Respect the on-demand rule.
- Don't treat `ARCHITECTURE.md` as a product doc. It's a coding convention doc.
- Don't guess about phase details. If you need them, ask the user to point you to the right `docs/phases/phase-{N}.md` file.
