use clap::{Parser, Subcommand};
use clap_complete::Shell;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "braint", version, about = "Personal brain CLI & TUI")]
pub struct Cli {
    #[command(subcommand)]
    pub cmd: Option<Command>,

    /// Output as NDJSON (one JSON object per line)
    #[arg(long, global = true)]
    pub json: bool,

    /// Override the braintd HTTP base URL
    #[arg(long, global = true, env = "BRAINT_URL")]
    pub url: Option<String>,

    /// Override the bearer auth token
    #[arg(long, global = true, env = "BRAINT_AUTH_TOKEN")]
    pub token: Option<String>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Capture a quick idea note tagged #idea (lands in Scratch unless project: is specified)
    Idea {
        /// Idea text and optional inline tags
        #[arg(trailing_var_arg = true, required = true)]
        text: Vec<String>,
    },
    /// Create a task (alias: todo)
    #[command(visible_alias = "todo")]
    Task {
        /// Task text and optional inline tags (when:today, project:x, repeat:daily, #tag)
        #[arg(trailing_var_arg = true, required = true)]
        text: Vec<String>,
    },
    /// Create a note (opens $EDITOR if no inline text is given)
    Note {
        /// Note text and optional inline tags
        #[arg(trailing_var_arg = true)]
        text: Vec<String>,
    },
    /// Mark a task as done
    Done {
        /// Entry UUID or unique hex prefix
        id: String,
    },
    /// Mark a task as cancelled
    Cancel {
        /// Entry UUID or unique hex prefix
        id: String,
    },
    /// Set task status (open, doing, blocked, done, cancelled)
    Status {
        /// Entry UUID or unique hex prefix
        id: String,
        /// Target status
        state: String,
    },
    /// Edit an entry (opens $EDITOR when no inline text or --kind is supplied)
    Edit {
        /// Entry UUID or unique hex prefix
        id: String,
        /// Re-type entry kind (task, note)
        #[arg(long)]
        kind: Option<String>,
        /// New title text (use `--` separator or plain text)
        #[arg(trailing_var_arg = true)]
        text: Vec<String>,
    },
    /// Add or remove tags on an entry (+tag, -tag, or bare tag)
    Tag {
        /// Entry UUID or unique hex prefix
        id: String,
        /// Tags to add or remove (+tag / -tag)
        #[arg(required = true)]
        tags: Vec<String>,
    },
    /// Soft-delete an entry
    Rm {
        /// Entry UUID or unique hex prefix
        id: String,
    },
    /// Create a directional link between two entries
    Link {
        /// Source entry UUID or prefix
        from: String,
        /// Target entry UUID or prefix
        to: String,
        /// Relationship direction (relates_to, parent_of, child_of, blocks, blocked_by)
        #[arg(default_value = "relates_to")]
        direction: String,
    },
    /// Remove a directional link between two entries
    Unlink {
        /// Source entry UUID or prefix
        from: String,
        /// Target entry UUID or prefix
        to: String,
        /// Relationship direction (relates_to, parent_of, child_of, blocks, blocked_by)
        #[arg(default_value = "relates_to")]
        direction: String,
    },
    /// List entries (defaults to active focus project unless --all or --scratch is set)
    Ls {
        /// Filter by kind (task, note)
        #[arg(long)]
        kind: Option<String>,
        /// Filter by life/area scope (e.g. work, personal, hobbies)
        #[arg(long)]
        scope: Option<String>,
        /// Filter by project name
        #[arg(long)]
        project: Option<String>,
        /// Filter by category (repeatable)
        #[arg(long = "category")]
        categories: Vec<String>,
        /// Filter by task status (open, doing, blocked, done, cancelled)
        #[arg(long)]
        status: Option<String>,
        /// Filter by tag (repeatable)
        #[arg(long = "tag")]
        tags: Vec<String>,
        /// Filter entries tagged when:today
        #[arg(long)]
        today: bool,
        /// List untriaged entries without any project: tag
        #[arg(long)]
        scratch: bool,
        /// Ignore active focus project filter
        #[arg(long)]
        all: bool,
        /// Maximum entries to return
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Full-text search across entries & documents
    Find {
        /// Search query terms
        #[arg(trailing_var_arg = true, required = true)]
        query: Vec<String>,
        /// Filter by kind (idea, task, note)
        #[arg(long)]
        kind: Option<String>,
        /// Filter by project name
        #[arg(long)]
        project: Option<String>,
        /// Maximum results to return
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Show full details & links for an entry
    Show {
        /// Entry UUID or unique hex prefix
        id: String,
    },
    /// Get, set, or clear the focused project context
    Focus {
        /// Project name to focus on (omit to print current focus)
        project: Option<String>,
        /// Clear active project focus
        #[arg(long)]
        clear: bool,
    },
    /// Manage linked documents (Phase 3)
    Doc {
        #[command(subcommand)]
        sub: DocSubcommand,
    },
    /// Sync with peers (Phase 5)
    Sync {
        #[command(subcommand)]
        sub: SyncSubcommand,
    },
    /// Generate shell completion scripts
    Completions {
        /// Target shell (bash, zsh, fish, powershell, elvish)
        shell: Shell,
    },
}

#[derive(Subcommand, Debug)]
pub enum DocSubcommand {
    /// Save a local file into a Document Provider (supports `project:<name> ./file`)
    Save {
        /// Target project:<name> and/or file path (e.g. `project:braint ./spec.md`)
        #[arg(trailing_var_arg = true, required = true)]
        target: Vec<String>,
        /// Target project name (overrides project: token & active focus)
        #[arg(long)]
        project: Option<String>,
        /// Explicit provider-relative URI (defaults to filename)
        #[arg(long)]
        uri: Option<String>,
        /// Override inferred document title
        #[arg(long)]
        title: Option<String>,
        /// Explicit Document Provider ID (e.g. local_fs, s3)
        #[arg(long)]
        provider: Option<String>,
        /// Optional entry UUID or prefix to link this document to
        #[arg(long)]
        link: Option<String>,
    },
    /// Read a document reference or content
    Get {
        /// Document UUID or unique hex prefix
        id: String,
        /// Write decoded document bytes to a local file instead of stdout
        #[arg(long)]
        out: Option<PathBuf>,
        /// Print metadata only without fetching content bytes
        #[arg(long)]
        meta: bool,
    },
    /// List document references
    Ls {
        /// Filter by provider ID
        #[arg(long)]
        provider: Option<String>,
        /// Filter by project name
        #[arg(long)]
        project: Option<String>,
        /// Full-text query over document title/summary
        #[arg(long = "query")]
        q: Option<String>,
    },
    /// Link a document reference to an entry
    Link {
        /// Document UUID or unique hex prefix
        doc_id: String,
        /// Entry UUID or unique hex prefix
        entry_id: String,
        /// Link direction (relates_to, parent_of, child_of, blocks, blocked_by)
        #[arg(default_value = "relates_to")]
        direction: String,
    },
    /// Remove a document reference
    Rm {
        /// Document UUID or unique hex prefix
        id: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum SyncSubcommand {
    /// Show configured peers and sync watermarks
    Status,
    /// Trigger immediate sync exchange with peers
    Now,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_core_v02_commands() {
        let c = Cli::try_parse_from(["braint", "task", "when:today", "ship phase 2"]).unwrap();
        assert!(matches!(c.cmd, Some(Command::Task { .. })));

        let alias = Cli::try_parse_from(["braint", "todo", "legacy alias"]).unwrap();
        assert!(matches!(alias.cmd, Some(Command::Task { .. })));

        let rm = Cli::try_parse_from(["braint", "rm", "a1b2c3"]).unwrap();
        assert!(matches!(rm.cmd, Some(Command::Rm { id }) if id == "a1b2c3"));

        let link = Cli::try_parse_from(["braint", "link", "aa11", "bb22", "blocks"]).unwrap();
        assert!(matches!(
            link.cmd,
            Some(Command::Link { from, to, direction })
            if from == "aa11" && to == "bb22" && direction == "blocks"
        ));

        let ls = Cli::try_parse_from(["braint", "--json", "ls", "--today", "--project", "core"])
            .unwrap();
        assert!(ls.json);
        assert!(matches!(
            ls.cmd,
            Some(Command::Ls {
                today: true,
                project: Some(_),
                ..
            })
        ));

        let note_empty = Cli::try_parse_from(["braint", "note"]).unwrap();
        assert!(matches!(note_empty.cmd, Some(Command::Note { text }) if text.is_empty()));

        let comp = Cli::try_parse_from(["braint", "completions", "bash"]).unwrap();
        assert!(matches!(
            comp.cmd,
            Some(Command::Completions { shell: Shell::Bash })
        ));

        let doc_save =
            Cli::try_parse_from(["braint", "doc", "save", "project:braint", "./spec.md"]).unwrap();
        assert!(matches!(
            doc_save.cmd,
            Some(Command::Doc {
                sub: DocSubcommand::Save { .. }
            })
        ));

        let doc_ls = Cli::try_parse_from(["braint", "doc", "ls", "--project", "braint"]).unwrap();
        assert!(matches!(
            doc_ls.cmd,
            Some(Command::Doc {
                sub: DocSubcommand::Ls {
                    project: Some(_),
                    ..
                }
            })
        ));
    }
}
