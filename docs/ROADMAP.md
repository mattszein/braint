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
| 4g | TUI animations + effects (`tachyonfx`)

## Upcoming Phases

### Phase 5 — Markdown files + notes plugin
Long-form entries promoted to markdown files on disk. `notify` watches external edits. Notes plugin: `note` verb, `notes list/edit`. TUI Notes view.

### Phase 6 — Focus, breakdown, triage
Structural executive-function features. `focus` filters views; `breakdown` decomposes tasks into 3–5 steps; `triage` walks scratch entries. TUI modal flows.

### Phase 7 — Event bus, jobs, hooks
In-process pub/sub. Scheduled jobs (cron-lite). Event-driven hooks. Causality metadata (`event_id`, `parent`, `chain_depth`). Daily-log plugin. TUI Events panel.

### Phase 8 — Search + crypto plugin
FTS5 full-text search. Crypto plugin: price fetching, thresholds, widget example.

### Phase 9 — Inbound MCP
Embed `rmcp` Streamable HTTP server. Expose verbs as MCP tools. Route B voice via LLM agent.

### Phase 10 — Polish, docs, release
Install path, systemd unit, README, quickstart, plugin author guide. 0.1 release.

## Definition of Done (MVP)

After a week of daily use: capture never fails; user prefers voice; TUI always open; digest read; breakdown helpful; triage not a chore; plugins feel extensible.
