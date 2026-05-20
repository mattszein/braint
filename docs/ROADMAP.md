# Build Roadmap

## Completed Phases

| Phase | Goal |
|-------|------|
| 0 | Workspace skeleton — compiles, CI green |
| 1 | Skeleton end-to-end — CLI → IPC → daemon → SQLite |
| 2 | Verb grammar — parser, confirmation, subscriptions, TUI bootstrap |
| 3 | Voice via Voxtype — integration recipe, keybind, notification confirm |
| 4a | Plugin infrastructure — SDK, manifest, lifecycle, hello plugin |
| 4b | Core lifecycle verbs + TUI task views (Today, Tasks) |
| 4c | Entry CRUD + TUI search/filters/detail overlay |
| 4d | TUI tag/untag, kind edit, tag filter |
| 4e | TUI redesign — Inspector layout, themes, PanelFocus |
| 4f | Persistent activity log + subscription wiring |
| 4g | TUI animations + effects (`tachyonfx`) |

## Upcoming Phases

### Phase 5 — Task Mastery (Internal)
Rename `todo` → `task` everywhere (verb, `EntryKind`, CLI, TUI, tests, DB migration). Weekly planning view: assign open tasks to days of the week. Daily ordering within the Today panel (explicit `position:`). Done review: preset lenses — day, week, month, quarter, year. Automatic (end-of-day/end-of-week summaries) or on-demand.

**Recurring task system:** A normal `task` entry carries a `recurring:` principal tag (e.g., `recurring:daily`, `recurring:weekly`). A lightweight scheduler scans for these tags and creates new `task` instances. Each instance is a real entry linked back to its parent. Not just a tag — a lightweight subsystem. May migrate to a dedicated template table later.

**Category-based recurring tasks:** User-defined category tags determine behavior. Examples: `wellness:` (surfaces during focus, `scope:always`), `habit:` (tracked for streaks), `routine:` (time-of-day bound). Categories are not hardcoded — the user defines them via tags. The system queries by category to decide when and how to surface them.

**Task linking:** Any entry can link to any other entry via the `entry_links` table: `from_entry_id`, `to_entry_id`, `link_type` (e.g., `relates_to`, `parent_of`, `blocks`). Works across all kinds (task ↔ idea, task ↔ note, task ↔ task). Referential integrity on delete. The TUI detail overlay shows linked entries.

### Phase 6a — Fizzy Kanban Plugin (External Integration)
`braint-plugin-fizzy` crate. Connects to self-hosted Fizzy at `http://homelab:8098`. One-way import of cards as braint `task` entries with `origin:fizzy`, `external_id:<fizzy_card_id>`, and `source:<board>` tags. Native braint tasks use `origin:braint` (implicit when absent). Webhook receiver for push updates. Breakdown: Fizzy-linked `task` entries can be decomposed into internal braint subtasks (stays in braint only). API endpoint details will be discovered during implementation.

### Phase 6b — Executive Functions (Breakdown, Triage, Focus)
**Breakdown modal:** Split any task (internal or Fizzy-linked) into 3–5 concrete steps. Two routes:
- **Route 1 — Configurable templates:** User-defined breakdown patterns (e.g., "deploy" → `1) staging, 2) review, 3) prod`). Stored in config TOML.
- **Route 2 — LLM breakdown:** Deferred to Phase 9. Routes task context to an LLM via MCP for intelligent decomposition.

**Triage modal:** Walk scratch entries, assign project + day.

**Focus view:** A dedicated TUI layout that replaces the Inspector. Shows tasks + linked notes for the current focus project. `scope:always` wellness nudges still surface. Triggered by `focus <project>` or a keybind.

**Focus filtering (`focus <project>`):** All views filter to current focus; `scope:always` items bypass. Two-way sync: `done`/`cancel`/`block` on a Fizzy-linked entry pushes status back to Fizzy.

### Phase 7 — Event Bus, Jobs, Hooks
In-process pub/sub. Scheduled jobs (cron-lite). Event-driven hooks. Causality metadata (`event_id`, `parent`, `chain_depth`). Daily-log plugin. TUI Events panel.

### Phase 8 — Search + Crypto Plugin
FTS5 full-text search. Crypto plugin: price fetching, thresholds, widget example.

### Phase 9 — Inbound MCP
Embed `rmcp` Streamable HTTP server. Expose verbs as MCP tools. Route B voice via LLM agent.

### Phase 10 — Polish, Docs, Release
Install path, systemd unit, README, quickstart, plugin author guide. 0.1 release.

## Dependency Graph

```
Phase 5 (task rename + planning + recurring)
    │
    ├──→ 6a Fizzy plugin (one-way import, webhooks)
    │        (parallel — only needs stable Entry model)
    │
    └──→ 6b Breakdown + Triage (needs Phase 5 task model)
             │
             └──→ Two-way Fizzy sync (needs 6a + 6b)
```

**Parallelization notes:**
- **6a** can start as soon as Phase 5's core task model is stable (one-way import is just "create entries from API").
- **6b** needs the Phase 5 task model + the `position:`/ordering system.
- Two-way sync is the final bridge — needs both Fizzy plugin plumbing and the lifecycle mutation paths.

## Definition of Done (MVP)

After a week of daily use: capture never fails; user prefers voice; TUI always open; digest read; breakdown helpful; triage not a chore; plugins feel extensible.
