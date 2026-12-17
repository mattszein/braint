# braint — Product Specification

> **North Star:** *"One personal brain across all my devices — capturing ideas, organizing projects and tasks, linking real documents, and letting plugins or AI agents act on them — offline-first and fully under my control."*

---

## 1. Overview

`braint` is a single-user, open-source personal cognitive service. It runs as a background daemon (`braintd`) on your computers and homelab, and as an offline-capable companion app on mobile.

### What It Covers
* **Projects** — containers of intent (code, homelab, learning, personal life).
* **Core Entries** — lightweight, fast-syncing `idea`, `task`, and `note` items.
* **Documents** — long-form files (Markdown folders, PDFs, S3 buckets) managed separately through pluggable Document Providers and linked to projects and entries.
* **Flexible Tagging & Search** — full-text search plus principal and free tags.
* **Task Actions & Plugins** — hooks, scheduled jobs, and actions attached to tasks on host machines.
* **Built-in MCP Server** — lets external AI assistants (Antigravity, Claude Desktop, CLI agents) and external voice tools read, act on, and save documents into your brain.

### Explicit Non-Goals
* **No built-in voice / STT engine.** Voice tools connect externally via MCP or CLI.
* **No mobile background daemon or mobile plugins.** Mobile runs offline locally and syncs in foreground; heavy plugins and jobs run on desktop/homelab hosts.
* **No multi-user SaaS or cloud lock-in.** Single owner, personal network (LAN / Tailscale).

---

## 2. Core Data Model (User View)

### 2.1 Scopes, Projects & Categories (3 Orthogonal Axes)
* **Scope** (`scope:<name>`, optional single arena): broad life/work arenas (`scope:work`, `scope:personal`, `scope:hobbies`).
* **Project** (`project:<name>`, optional container): concrete initiatives (`project:braint`, `project:music-app`, `project:speaker-tuning`). Entries without a `project:` tag land in **Scratch** until triaged.
* **Categories** (`category:<name>`, alias `cat:`, multi-valued): cross-cutting topics or crafts (`category:sound`, `category:apps`, `category:health`). An entry like `music-app` can live in `scope:hobbies`, `project:music-app`, with both `category:sound` and `category:apps`.

### 2.2 Core Entries
Core entries stay lightweight across **two core types** (`task` and `note`) so search and mobile sync are always instant:

| Kind | Role | Lifecycle |
|---|---|---|
| **`task`** | Actionable work | `open` → `doing` / `blocked` → `done` or `cancelled` |
| **`note`** | Thoughts, ideas (`#idea`), quick notes, snippets, references | Tagged `#idea`, organized by scope/project/category, or linked |

*(The `braint idea "..."` shorthand verb creates a `note` tagged `#idea` and lands in Scratch unless `project:` is specified.)*

### 2.3 Documents (Separate from Core Entries)
Long-form files — design specs, Markdown folders, PDFs, research reports, or assets — are **not stuffed into the core entry table**:
* Actual files live in a **Document Provider** (e.g., local Markdown directories on your machine, or an S3-compatible bucket like MinIO, R2, or AWS S3).
* Core `braint` stores lightweight **Document References** (title, provider, URI, tags, project, links, and searchable summary).
* Editing a local Markdown file in `nvim`/VS Code/Obsidian updates its metadata index automatically; saving a file to S3 makes it accessible across desktop, homelab, and mobile without external folder-sync tools.

### 2.4 Two-Tier Tags
Tags are expected to evolve as you use the system:
* **Principal tags** (understood by core views and schedulers):
  * `scope:<name>` — life arena (`work`, `personal`, `hobbies`)
  * `project:<name>` — project membership (blank = Scratch)
  * `category:<name>` *(alias `cat:`)* — multi-valued topic/craft (`sound`, `apps`, `health`)
  * `pin:always` *(legacy alias `scope:always`)* — surfaces item even while focused on another project or scope
  * `status:<state>` — `open`, `doing`, `blocked`, `done`, `cancelled`
  * `priority:<level>` — `low`, `normal`, `high`, `urgent`
  * `when:<horizon>` — `today`, `tomorrow`, `YYYY-MM-DD`, `week`, `someday`
  * `due:<date>` — real deadline (`YYYY-MM-DD`)
  * `repeat:<rule>` — `daily`, `weekdays`, `weekly`, `monthly`
* **Free tags** — anything you want (`#rust`, `#homelab`, `wellness:`, `habit:`, `energy:low`, `ai:ready`).
* **Governance:** A tag only becomes principal when multiple core features or plugins need to query it consistently.

### 2.5 Links
Any entry or document reference can link to another using three canonical relationships:
* `parent_of` (e.g., breaking a task into 3–5 subtasks)
* `blocks` (dependency between tasks)
* `relates_to` (connecting ideas, notes, tasks, and documents)

---

## 3. Simplified Command & Verb Surface

A small, consistent set of commands for humans in the CLI and TUI quick-command bar (structured apps and MCP use typed APIs directly). Entry IDs accept **short prefixes** (e.g., first 6–8 chars) so you never type full UUIDs.

| Category | Command | Example |
|---|---|---|
| **Create** | `idea` *(default)*, `task`, `note` | `braint task project:homelab when:today #net "audit firewall rules"` |
| **Lifecycle** | `done`, `cancel`, `status` | `braint done a1b2c3` · `braint status a1b2c3 blocked` |
| **Edit & Tag** | `edit`, `tag`, `rm` | `braint tag a1b2c3 +urgent -someday` · `braint edit a1b2c3` *(opens `$EDITOR` if no text)* |
| **Link** | `link`, `unlink` | `braint link a1b2c3 d4e5f6 blocks` |
| **Query** | `ls`, `find`, `show`, `focus` | `braint ls --today` · `braint find "sqlite"` · `braint focus homelab` |
| **Documents** | `doc save\|get\|ls\|link\|rm` | `braint doc save project:braint ./spec.md` |
| **Sync & UI** | `sync`, `braint` *(no args)* | `braint sync` · `braint` *(opens TUI)* |
| **Plugins** | `<plugin> <subcommand>` | `braint <plugin> ...` |

---

## 4. Key Capabilities

* **Focus as a lens, not a wall:** Focusing on `project:braint` or filtering by `scope:work` narrows your active view and sets default capture context, while `pin:always` items (health nudges, appointments) still surface.
* **Breakdown:** Split any overwhelming task into 3–5 concrete linked subtasks (`parent_of`) manually, via template, or by asking an MCP AI agent.
* **Recurring tasks:** Tasks tagged `repeat:` spawn trackable daily/weekly/monthly instances automatically, linked back to their template.
* **Pluggable task actions:** Host plugins can watch tags/events, run background actions, attach resulting documents, and update task status.
* **MCP server:** External AI agents can query projects/tasks, create or update entries, break down tasks, execute automations, and save documents into projects.
* **Multi-surface experience:**
  * **CLI (`braint`)** — scripting, pipes, `--json` NDJSON output.
  * **TUI (`ratatui`)** — fast terminal dashboard with projects/focus, scratch triage, today/week tasks, documents, and activity stream.
  * **Desktop, Web & Mobile (`Dioxus`)** — visual client everywhere, with full offline mode on mobile.
  * **Widgets (Future)** — glanceable OS widgets driven by live daemon events.

---

## 5. Core Scenarios

### 1. Terminal Capture & Triage
While coding with `focus` set to `braint`:
* You run `braint task when:today "add HLC receive() tests" #tests` — it attaches to `project:braint`, shows up immediately in Today, and syncs automatically to your other devices.
* A random non-work thought hits: `braint idea "look into solar battery backup"` — lands cleanly in **Scratch** for later triage.

### 2. Mobile Task Triggers Homelab Action
* On your phone (offline on the subway), you create a task: `project:homelab #research "benchmark MinIO vs Garage on ARM"`.
* When signal returns, the mobile app syncs to your **homelab daemon** over Tailscale.
* A homelab plugin or AI automation picks up `#research`, runs the job, saves the Markdown report to your S3/local document store, links it to the task, and marks it done/ready for review.
* Next time you open your laptop, both the task update and linked report are already there.

### 3. Homelab Offline — Laptop & Mobile Still Work
* Your homelab server is powered off or unreachable.
* You create tasks on your laptop; it works completely normally offline.
* When you open the mobile app on your LAN or Tailscale, it detects the homelab is down, syncs directly with your laptop daemon, and shows your new tasks.
* When the homelab comes back online, everything reconciles automatically without losing a single change.

### 4. AI Assistant via MCP (Antigravity / Claude Desktop)
* Inside Antigravity or Claude Desktop, you ask: *"Review my open tasks for `project:braint`, read the linked architecture doc, and save a migration checklist as `migration-plan.md` in the project."*
* The assistant queries `braintd` over MCP, reads the tasks and document, saves `migration-plan.md` into your configured Document Provider, creates a `DocumentRef` tagged `project:braint`, and links it to the relevant task.

### 5. Local Folders & S3 Documents Side by Side
* Quick snippets stay as lightweight `note` entries in SQLite.
* Long-form specs live in a local Markdown folder (editable in `nvim`/Obsidian) or an S3/MinIO bucket (accessible on mobile too), indexed and linked directly to your tasks and projects.

### 6. External Voice App via MCP
* You use any third-party voice dictation or assistant app connected to `braintd`'s MCP endpoint.
* You speak naturally; the external app turns speech into a structured `create_task` or `create_idea` MCP call. `braint` stays simple and voice-agnostic.
