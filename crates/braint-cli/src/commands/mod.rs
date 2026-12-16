pub mod cancel;
pub mod confirm;
pub mod crud;
pub mod ingest;
pub mod lifecycle;
pub mod link;
pub mod recurring;
pub mod review;
pub mod tasks;

use crate::args::{Cli, Command, RecurringSubcommand, TasksSubcommand};
use crate::output::OutputMode;
use braint_proto::Source;

pub async fn dispatch(cli: &Cli) -> crate::error::Result<()> {
    let mode = OutputMode::from_flag(cli.json);
    let source: Source = cli.source.map(Into::into).unwrap_or(Source::Cli);
    let socket = socket_path(cli);

    match &cli.cmd {
        Some(Command::Ingest { text }) => ingest::run("", text, source, &socket, &mode).await,
        Some(Command::Idea { text }) => ingest::run("idea", text, source, &socket, &mode).await,
        Some(Command::Todo { text }) => ingest::run("todo", text, source, &socket, &mode).await,
        Some(Command::Note { text }) => ingest::run("note", text, source, &socket, &mode).await,
        Some(Command::Capture { text }) => {
            ingest::run("capture", text, source, &socket, &mode).await
        }
        Some(Command::Confirm { pending_id }) => confirm::run(pending_id, &socket, &mode).await,
        Some(Command::Cancel { pending_id }) => cancel::run(pending_id, &socket, &mode).await,
        Some(Command::Done { entry_id }) => lifecycle::run("done", entry_id, &socket, &mode).await,
        Some(Command::Block { entry_id }) => {
            lifecycle::run("block", entry_id, &socket, &mode).await
        }
        Some(Command::Unblock { entry_id }) => {
            lifecycle::run("unblock", entry_id, &socket, &mode).await
        }
        Some(Command::View { entry_id }) => crud::view(entry_id, &socket, &mode).await,
        Some(Command::Update { entry_id, body }) => {
            crud::update(entry_id, body, &socket, &mode).await
        }
        Some(Command::Delete { entry_id }) => crud::delete(entry_id, &socket, &mode).await,
        Some(Command::Tag { entry_id, tags }) => crud::tag(entry_id, tags, &socket, &mode).await,
        Some(Command::Untag { entry_id, tags }) => {
            crud::untag(entry_id, tags, &socket, &mode).await
        }
        Some(Command::Retype { entry_id, kind }) => {
            crud::retype(entry_id, kind, &socket, &mode).await
        }
        Some(Command::Tasks { sub }) => match sub {
            TasksSubcommand::List {
                project,
                status,
                today,
            } => {
                tasks::list(
                    project.as_deref(),
                    status.as_deref(),
                    *today,
                    &socket,
                    &mode,
                )
                .await
            }
            TasksSubcommand::Cancel { entry_id } => {
                lifecycle::run("cancel", entry_id, &socket, &mode).await
            }
        },
        Some(Command::Link {
            from_id,
            to_id,
            r#type,
        }) => link::link(from_id, to_id, r#type, &socket, &mode).await,
        Some(Command::Unlink {
            from_id,
            to_id,
            r#type,
        }) => link::unlink(from_id, to_id, r#type, &socket, &mode).await,
        Some(Command::Links { entry_id }) => link::list_links(entry_id, &socket, &mode).await,
        Some(Command::Review { since }) => review::run(since, &socket, &mode).await,
        Some(Command::Recurring { sub }) => match sub {
            RecurringSubcommand::List => recurring::list(&socket, &mode).await,
        },
        None => {
            // No subcommand: check if stdin is a TTY
            if is_terminal::IsTerminal::is_terminal(&std::io::stdin()) {
                // TTY → launch TUI
                let client = braint_client::Client::connect(&socket)
                    .await
                    .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;
                crate::tui::run(client).await
            } else {
                // piped stdin: read and ingest as idea
                use std::io::Read;
                let mut text = String::new();
                std::io::stdin()
                    .read_to_string(&mut text)
                    .map_err(crate::error::CliError::Io)?;
                ingest::run("idea", text.trim(), source, &socket, &mode).await
            }
        }
    }
}

fn socket_path(cli: &Cli) -> String {
    cli.socket.clone().unwrap_or_else(|| {
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        runtime_dir
            .join("braint.sock")
            .to_string_lossy()
            .to_string()
    })
}
