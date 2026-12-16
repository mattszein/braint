use clap::{Parser, Subcommand, ValueEnum};

/// Source of the ingest request.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum SourceArg {
    Cli,
    Voice,
}

impl From<SourceArg> for braint_proto::Source {
    fn from(s: SourceArg) -> Self {
        match s {
            SourceArg::Cli => Self::Cli,
            SourceArg::Voice => Self::Voice,
        }
    }
}

#[derive(Parser)]
#[command(name = "braint", about = "Personal daemon CLI")]
pub struct Cli {
    #[command(subcommand)]
    pub cmd: Option<Command>,

    /// Output as NDJSON
    #[arg(long, global = true)]
    pub json: bool,

    /// Override the source tag (default: cli)
    #[arg(long, global = true)]
    pub source: Option<SourceArg>,

    /// Override the Unix socket path
    #[arg(long, global = true)]
    pub socket: Option<String>,
}

#[derive(Subcommand)]
pub enum Command {
    /// Ingest raw text as an idea (default verb)
    Ingest {
        /// The text to ingest
        text: String,
    },
    /// Capture an idea
    Idea {
        /// The text to ingest
        text: String,
    },
    /// Create a task
    Todo {
        /// The text to ingest
        text: String,
    },
    /// Create a note
    Note {
        /// The text to ingest
        text: String,
    },
    /// Capture text (alias for idea)
    Capture {
        /// The text to ingest
        text: String,
    },
    /// Confirm a pending voice entry
    Confirm {
        /// The pending entry UUID
        pending_id: String,
    },
    /// Cancel a pending voice entry
    Cancel {
        /// The pending entry UUID
        pending_id: String,
    },
    /// Mark a todo as done
    Done {
        /// The entry UUID
        entry_id: String,
    },
    /// Block a todo (mark as blocked)
    Block {
        /// The entry UUID
        entry_id: String,
    },
    /// Unblock a todo
    Unblock {
        /// The entry UUID
        entry_id: String,
    },
    /// View an entry's details
    View {
        /// The entry UUID
        entry_id: String,
    },
    /// Update an entry's body text
    Update {
        /// The entry UUID
        entry_id: String,
        /// New body text
        body: String,
    },
    /// Delete an entry permanently
    Delete {
        /// The entry UUID
        entry_id: String,
    },
    /// Add tags to an entry (e.g. status:done #foo priority:high)
    Tag {
        /// The entry UUID
        entry_id: String,
        /// Tags to add (e.g. status:done #foo)
        #[arg(required = true)]
        tags: Vec<String>,
    },
    /// Remove tags from an entry (e.g. status:done #foo)
    Untag {
        /// The entry UUID
        entry_id: String,
        /// Tags to remove (e.g. status:done #foo)
        #[arg(required = true)]
        tags: Vec<String>,
    },
    /// Change the kind of an entry (idea, todo, note, capture)
    Retype {
        /// The entry UUID
        entry_id: String,
        /// New kind: idea, todo, note, or capture
        kind: String,
    },
    /// Task management subcommands
    Tasks {
        #[command(subcommand)]
        sub: TasksSubcommand,
    },
    /// Link two entries together
    Link {
        /// Source entry UUID
        from_id: String,
        /// Target entry UUID
        to_id: String,
        /// Relationship type (relates-to, parent-of, child-of, blocks, blocked-by)
        #[arg(long, default_value = "relates-to")]
        r#type: String,
    },
    /// Remove a link between two entries
    Unlink {
        /// Source entry UUID
        from_id: String,
        /// Target entry UUID
        to_id: String,
        /// Relationship type (relates-to, parent-of, child-of, blocks, blocked-by)
        #[arg(long)]
        r#type: String,
    },
    /// List links for an entry
    Links {
        /// The entry UUID
        entry_id: String,
    },
    /// Review done tasks filtered by time window
    Review {
        /// Time window: day, week, month, quarter, year
        #[arg(long, default_value = "week")]
        since: String,
    },
    /// Recurring task management subcommands
    Recurring {
        #[command(subcommand)]
        sub: RecurringSubcommand,
    },
}

#[derive(Subcommand)]
pub enum TasksSubcommand {
    /// List tasks with optional filters
    List {
        /// Filter by project
        #[arg(long)]
        project: Option<String>,
        /// Filter by status (open, done, cancelled, blocked)
        #[arg(long)]
        status: Option<String>,
        /// Show only tasks tagged when:today
        #[arg(long)]
        today: bool,
    },
    /// Cancel a task (lifecycle mutation)
    Cancel {
        /// The entry UUID
        entry_id: String,
    },
}

#[derive(Subcommand)]
pub enum RecurringSubcommand {
    /// List recurring task templates with last spawn date
    List,
}
