# braint — Personal Daemon

## North Star

> "My computer remembers everything I tell it, does the boring work while I keep coding, and surfaces the right thing at the right time — even without internet, even across devices."

## What It Is

A background daemon that lives on your machines, captures what you tell it — by voice, CLI, or widget — runs tasks on your behalf, and shows glanceable info through configurable widgets. Everything is a plugin. Everything you capture and every action it takes is stored, tagged, and searchable. Offline-first, single user, syncs across your own devices, open source.

**Who it's for.** Terminal-first, multi-device users who value owning their data, work across several machines, and don't want their thinking trapped inside someone else's app.

**What it isn't.** Not Obsidian (not a notes app — though notes are one plugin). Not Raycast or Alfred (not a launcher). Not Home Assistant (not for IoT). Not Siri or Alexa (not cloud-bound, not closed, and not voice-only — typing is a first-class path). The closest mental model is a personal Jarvis, but reachable equally by voice, terminal, or widget: ambient, modular, yours.

## Core Loop

```
capture  →  scratch  →  focus-aware triage  →  next actionable step  →  daily review
   ↑                                                                          │
   └──────────────────────────────────────────────────────────────────────────┘
```

You speak, type, or click a thought — it lands. Untriaged stuff sits in scratch. You triage it into projects with focus-aware defaults. Triaged items become next-actionable steps. At the end of the day, you review what happened. Tomorrow, repeat.

## Features

### Built (Phase 0–4)

- **Cargo workspace** with crates: `proto`, `core`, `client`, `daemon`, `cli`, `plugin-sdk`, `plugin-hello`
- **Local IPC**: JSON-RPC 2.0 over UDS (`interprocess`), length-prefixed framing
- **SQLite storage** (`rusqlite`, WAL mode) with migrations
- **Verb grammar**: `idea`, `task`, `note`, `capture` (alias for `idea`), `done`, `cancel`, `block`, `unblock`, `update`, `delete`, `tag`, `untag`, `view`, `retype`
- **Principal tags**: `project:`, `type:`, `status:`, `priority:`, `when:`, `due:`, `scope:`, `repeat:`
- **Free tags** via `#tag`
- **Voice integration** via Voxtype (Route A — direct; Route B — LLM via MCP)
- **Confirmation flow** for voice input
- **Streaming subscriptions** (`Scratch` + `RecentActivity` topics)
- **TUI inspector** (`ratatui`): Inspector layout (topbar, left/today/activity panels, detail strip, footer), themes (violet/gruvbox/nord), search, filters, global filter, detail overlay, tag add/remove, kind cycle, animations (`tachyonfx`)
- **Plugin infrastructure**: subprocess JSON-RPC, `--manifest` flag, lifecycle (crash detection, restart, graceful shutdown), governance (verb uniqueness, event namespacing)
- **Activity log** (append-only, separate from `entries` table)

### In Progress / Next

| Phase | Feature |
|-------|---------|
| 5 | Task Mastery — `todo`→`task` rename, weekly planning, daily ordering, recurring scheduler, wellness nudges, task linking, done review (day/week/month/quarter/year) |
| 6a | Fizzy Kanban Plugin — one-way import with `origin:fizzy` + `external_id:`, webhooks, breakdown of external cards |
| 6b | Executive Functions — template breakdown, triage modal, focus view/layout, two-way Fizzy sync |
| 7 | Event bus, jobs, hooks, daily-log plugin |
| 8 | Search plugin (FTS5) + crypto plugin |
| 9 | Inbound MCP (`rmcp`, Streamable HTTP) |
| 10 | Release polish |

### Post-MVP Roadmap

1. Multi-device sync (cr-sqlite research)
2. Phone capture (Telegram bot / PWA)
3. AI router plugin (LLM fallback for natural language)
4. Learning, news, calendar plugins
5. Analytics digest

## Key Design Decisions

- **Projects are the backbone; principal tags are the structure.** A project is any container of intent (code, life, learning, work). Principal tags drive widgets and queries; free tags describe.
- **Principal-tag governance:** a tag becomes principal only when core/system plugins query for it across multiple contexts. External plugins can define prefixed namespaces (`crypto:asset:btc`) without polluting the principal namespace.
- **Storage:** SQLite row for metadata; markdown file on disk when body is worth reading. Promotion by need, not by type.
- **Daemon is the serializer** for every entry write. All writes — plugin, verb router, external markdown edit — go through per-entry serialization.
- **Rule-based routing first, LLM optional.** The `ai-router` plugin is opt-in; core works offline with zero LLM code.
- **Confirmation policy:** voice direct-match confirms; CLI/typed does not. Destructive actions always confirm.
- **Focus is a lens, not a wall.** `scope:always` items (rest reminders, health) always surface regardless of focus.
- **Breakdown** enforces 3–5 concrete, executable steps. Route 1: configurable templates (user-defined patterns). Route 2: LLM via MCP (Phase 9). Too many steps → offer promotion to project.
- **Task linking:** Any entry can link to any other entry via the `entry_links` table (`from_entry_id`, `to_entry_id`, `link_type`: `relates_to`, `parent_of`, `blocks`). Referential integrity on delete. Shown in detail overlay and focus view.
- **Origin tagging:** Native entries carry `origin:braint` (implicit). External entries (Fizzy) carry `origin:fizzy` + `external_id:<id>`.
- **Category-based recurring tasks:** User-defined category tags (e.g., `wellness:`, `habit:`, `routine:`) determine how recurring tasks behave. `wellness:` surfaces during focus with `scope:always`. Categories are tags, not hardcoded.
- **Notifications:** interrupt (now), ambient (badge/count), digest (batch summary).
- **Self-logging:** every action is an entry. Analytics is just queries.
- **Sync:** peer-to-peer, offline-first, Tailscale recommended. No master device.
- **Phone capture:** thin client (bot/PWA), not full daemon.

## Success Criteria (MVP)

After a week of single-user daily use:

- Capture has never failed
- The user prefers dictating to the daemon over writing in another tool
- The TUI inspector is open in a tmux pane or terminal tab most of the working day
- The end-of-day digest is something the user actually reads
- The breakdown verb has been used on a real task and helped it move
- Scratch has been triaged at least a few times without it feeling like a chore
- Adding a new plugin feels obvious enough that a contributor could try
