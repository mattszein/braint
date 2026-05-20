# Improvement Ideas for braint

## Architecture & Plugin System

1.  **Standardize Plugin Entry Creation**:
    - **Current**: Plugins generate their own `DeviceId` and `HybridLogicalClock` for new entries.
    - **Proposed**: The Daemon should be responsible for stamping entries with the correct `DeviceId` and `HLC` if they are missing or if the plugin doesn't have "authority" to set them. This ensures consistency across the HLC timeline.

2.  **Plugin Sandboxing (WASM)**:
    - **Idea**: Explore using `wasmtime` to run plugins. This would allow for better security, cross-platform distribution of plugins, and easier "one-click" installation.

3.  **Capability-Based Security for Plugins**:
    - **Idea**: Implement a manifest-level permission system. A plugin should declare if it needs "read-all" access or just access to its own entries.

## TUI Enhancements

4.  **Batch Operations**:
    - **Idea**: Allow selecting multiple entries in the Today or Tasks panels (e.g., using spacebar) and applying a verb to all of them (e.g., `done`, `tag`, `delete`).

5.  **Custom Keybindings**:
    - **Idea**: Move keybindings from hardcoded values to a `config.toml`. Support Vim-like navigation (`j`/`k`, `/` for search) by default or as a toggleable theme.

6.  **Interactive Scratch Triage**:
    - **Idea**: A dedicated "Triage Mode" in the TUI that walks through the `scratch` (Idea) entries one by one, prompting the user to assign a project, tags, or convert them to a task.

## CLI & User Experience

7.  **Shell Autocompletion**:
    - **Idea**: Generate shell completion scripts (for Zsh/Fish/Bash) that dynamically suggest project names and existing tags when typing a command.

8.  **Ephemeral Editor Integration**:
    - **Idea**: If a verb like `note` or `update` is called without a body, the CLI could spawn the user's `$EDITOR` for multi-line input.

## Data & Storage

9.  **Attachment Support**:
    - **Idea**: Allow entries to link to local files (images, PDFs, or even code snippets). Store these in a managed `attachments/` folder.

10. **Full-Text Search (FTS5)**:
    - **Current**: Search is likely basic SQL `LIKE` or manual filtering.
    - **Proposed**: Integrate SQLite's FTS5 for fast, ranked search results across body text and tags.

11. **P2P Sync Research**:
    - **Idea**: Start experimenting with `cr-sqlite` (Conflict-free Replicated SQLite) to enable seamless sync between multiple daemon instances without a central server.
