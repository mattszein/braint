# braint — The Idea

> **One personal brain across all my devices — offline-first, owned by me, and open to my tools and AI agents.**

`braint` is a lightweight background daemon written in Rust that holds your **projects**, **ideas**, **tasks**, **quick notes**, and **links to your documents**.

You talk to it from wherever you already work:
* **Terminal** — fast CLI commands or a keyboard-driven TUI
* **Desktop, Web & Mobile** — one cross-platform app
* **AI Agents & Automations** — via a built-in **MCP server** (Antigravity, Claude Desktop, coding agents, external voice apps, or custom scripts)

---

## The Core Loop

```text
capture  →  scratch  →  triage  →  act (you, plugin, or AI)  →  review
```

1. **Capture** an idea, task, or note with zero friction.
2. **Scratch** catches anything untriaged so you never lose a thought.
3. **Triage** into projects and tags when you have a moment.
4. **Act** on tasks yourself, let a plugin trigger an action, or let an AI agent execute it over MCP.
5. **Review** what actually moved via an append-only activity history.

---

## Five Core Principles

1. **Offline-first, multi-device.** Desktop, laptop, homelab, and mobile each hold a local copy of your core brain. A task added on mobile reaches your homelab; if your homelab is offline, your laptop and phone still work and sync directly with each other.
2. **Fast structured core, pluggable documents.** Ideas, tasks, and short notes live in SQLite and sync instantly. Heavy documents (Markdown folders, PDFs, S3 buckets) are managed separately by pluggable document providers and linked from core.
3. **Flexible tags.** Everything is searchable by project, text, and tags — with a small set of structural tags (`project:`, `status:`, `when:`, `due:`, `repeat:`, `priority:`, `scope:`) and unlimited free tags.
4. **AI by protocol, not baked in.** `braint` exposes an MCP server instead of locking you into one LLM or building its own voice engine. External AI tools and voice apps plug in cleanly.
5. **Plugins for actions.** Tasks can trigger real work — homelab jobs, hooks, external integrations, or custom document backends — without bloating the core.
