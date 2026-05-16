//! Event loop: multiplexes crossterm keyboard events and subscription notifications.

use super::app::{App, AppView, Mode};
use braint_client::Client;
use braint_core::parse_verb;
use braint_proto::{
    EntryChangeNotification, EntryFilter, EntryKind, IngestRequest, JsonRpcNotification,
    ListRequest, ListResponse, METHOD_INGEST, METHOD_LIST, Source, SubscribeRequest,
    SubscriptionTopic,
};
use crossterm::event::{Event, EventStream, KeyCode, KeyModifiers};
use futures::StreamExt;
use ratatui::{Terminal, backend::Backend};

fn today_start_ms() -> u64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    (now - now % 86400) * 1000
}

pub async fn run<B: Backend>(
    terminal: &mut Terminal<B>,
    mut client: Client,
) -> crate::error::Result<()> {
    let mut app = App::new();

    // Subscription 1: all entries — feeds scratch + activity panels.
    // Single subscription avoids duplicate-notification bug (Phase 2 lesson).
    let (_sub_id, mut events_rx) = client
        .subscribe(&SubscribeRequest {
            topic: SubscriptionTopic::Scratch,
            filter: EntryFilter::default(),
        })
        .await
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    // Subscription 2: todos only — feeds shared task cache (both Tasks sub-panels).
    let (_tasks_sub_id, mut tasks_rx) = client
        .subscribe(&SubscribeRequest {
            topic: SubscriptionTopic::RecentActivity,
            filter: EntryFilter {
                kind: Some(EntryKind::Todo),
                ..Default::default()
            },
        })
        .await
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    // Initial snapshot: all entries for scratch (newest at top).
    if let Ok(resp) = client
        .send::<ListRequest, ListResponse>(
            METHOD_LIST,
            &ListRequest {
                filter: EntryFilter::default(),
                limit: Some(200),
            },
        )
        .await
    {
        for entry in resp.entries.into_iter().rev() {
            app.scratch.push(entry);
        }
    }

    // Initial snapshot: today's entries for activity panel.
    if let Ok(resp) = client
        .send::<ListRequest, ListResponse>(
            METHOD_LIST,
            &ListRequest {
                filter: EntryFilter {
                    since_ms: Some(today_start_ms()),
                    ..Default::default()
                },
                limit: Some(200),
            },
        )
        .await
    {
        for entry in resp.entries.into_iter().rev() {
            app.activity
                .push(&entry, braint_proto::EntryChange::Created);
        }
    }

    // Initial snapshot: all todos for task cache.
    if let Ok(resp) = client
        .send::<ListRequest, ListResponse>(
            METHOD_LIST,
            &ListRequest {
                filter: EntryFilter {
                    kind: Some(EntryKind::Todo),
                    ..Default::default()
                },
                limit: Some(200),
            },
        )
        .await
    {
        for entry in resp.entries.into_iter().rev() {
            app.tasks.entries.insert(0, entry);
        }
    }

    terminal
        .draw(|f| app.render(f))
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    let mut event_stream = EventStream::new();

    loop {
        tokio::select! {
            Some(event_result) = event_stream.next() => {
                match event_result {
                    Ok(Event::Key(key))
                        if handle_key(&mut app, key, &mut client).await? =>
                    {
                        break;
                    }
                    Ok(Event::Key(_)) => {}
                    Err(_) => break,
                    _ => {}
                }
                terminal.draw(|f| app.render(f)).map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;
            }
            // General subscription: updates scratch + activity.
            Some(bytes) = events_rx.recv() => {
                if let Ok(notif) = serde_json::from_slice::<JsonRpcNotification<EntryChangeNotification>>(&bytes) {
                    app.scratch.on_change(notif.params.change, notif.params.entry.clone());
                    app.activity.push(&notif.params.entry, notif.params.change);
                }
                terminal.draw(|f| app.render(f)).map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;
            }
            // Tasks subscription: updates shared task cache only.
            Some(bytes) = tasks_rx.recv() => {
                if let Ok(notif) = serde_json::from_slice::<JsonRpcNotification<EntryChangeNotification>>(&bytes) {
                    app.tasks.on_change(notif.params.change, notif.params.entry);
                }
                terminal.draw(|f| app.render(f)).map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;
            }
        }
    }

    Ok(())
}

/// Returns true if the app should quit.
async fn handle_key(
    app: &mut App,
    key: crossterm::event::KeyEvent,
    client: &mut Client,
) -> crate::error::Result<bool> {
    match app.mode {
        Mode::Normal => handle_normal(app, key, client).await,
        Mode::Help => {
            match key.code {
                KeyCode::Char('q') | KeyCode::Char('?') | KeyCode::Esc => {
                    app.mode = Mode::Normal;
                }
                _ => {}
            }
            Ok(false)
        }
        Mode::Command => handle_command(app, key, client).await,
    }
}

async fn handle_normal(
    app: &mut App,
    key: crossterm::event::KeyEvent,
    client: &mut Client,
) -> crate::error::Result<bool> {
    // Global keys work in both views.
    match key.code {
        KeyCode::Char('q') => return Ok(true),
        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            return Ok(true);
        }
        KeyCode::Char('?') => {
            app.mode = Mode::Help;
            return Ok(false);
        }
        KeyCode::Char(':') => {
            app.mode = Mode::Command;
            app.command.clear();
            return Ok(false);
        }
        _ => {}
    }

    match app.view {
        AppView::Scratch => match key.code {
            KeyCode::Char('j') | KeyCode::Down => app.scratch.next(),
            KeyCode::Char('k') | KeyCode::Up => app.scratch.prev(),
            KeyCode::Char('t') => app.view = AppView::Tasks,
            _ => {}
        },
        AppView::Tasks => {
            match key.code {
                KeyCode::Esc => {
                    app.view = AppView::Scratch;
                }
                KeyCode::Char('j') | KeyCode::Down => app.tasks.nav_next(),
                KeyCode::Char('k') | KeyCode::Up => app.tasks.nav_prev(),
                KeyCode::Tab => app.tasks.toggle_focus(),
                KeyCode::Char('d') => {
                    run_lifecycle(app, client, "done").await;
                }
                KeyCode::Char('c') => {
                    run_lifecycle(app, client, "cancel").await;
                }
                KeyCode::Char('b') => {
                    run_lifecycle(app, client, "block").await;
                }
                KeyCode::Char('t') => {
                    // pressing t again goes back to scratch
                    app.view = AppView::Scratch;
                }
                _ => {}
            }
        }
    }

    Ok(false)
}

async fn handle_command(
    app: &mut App,
    key: crossterm::event::KeyEvent,
    client: &mut Client,
) -> crate::error::Result<bool> {
    match key.code {
        KeyCode::Esc => {
            app.mode = Mode::Normal;
            app.command.clear();
        }
        KeyCode::Enter => {
            let cmd = app.command.trim().to_string();
            app.command.clear();
            app.mode = Mode::Normal;
            if !cmd.is_empty() {
                run_command(app, client, &cmd).await;
            }
        }
        KeyCode::Backspace => {
            app.command.pop();
        }
        KeyCode::Char(c) => {
            app.command.push(c);
        }
        _ => {}
    }
    Ok(false)
}

/// Send a lifecycle verb for the currently selected task in the Tasks view.
async fn run_lifecycle(app: &mut App, client: &mut Client, verb: &str) {
    let entry_id = app.tasks.selected_entry().map(|e| e.id);
    let id = match entry_id {
        Some(id) if !id.0.is_nil() => id,
        _ => {
            app.status = "no task selected".to_string();
            return;
        }
    };
    let text = format!("{verb} {id}");
    let req = IngestRequest {
        text,
        source: Source::Cli,
    };
    match client
        .send::<IngestRequest, braint_proto::IngestResponse>(METHOD_INGEST, &req)
        .await
    {
        Ok(braint_proto::IngestResponse::Committed { entry_id, .. }) => {
            app.status = format!("{verb}: {}", &entry_id.to_string()[..8]);
        }
        Ok(_) => {}
        Err(e) => {
            app.status = format!("error: {e}");
        }
    }
}

async fn run_command(app: &mut App, client: &mut Client, cmd: &str) {
    match parse_verb(cmd) {
        Err(e) => {
            app.status = format!("error: {e}");
        }
        Ok(_) => {
            let req = IngestRequest {
                text: cmd.to_string(),
                source: Source::Cli,
            };
            match client
                .send::<IngestRequest, braint_proto::IngestResponse>(METHOD_INGEST, &req)
                .await
            {
                Ok(braint_proto::IngestResponse::Committed { entry_id, .. }) => {
                    app.status = format!("captured: {entry_id}");
                }
                Ok(braint_proto::IngestResponse::Pending { pending_id, .. }) => {
                    app.status = format!("pending: {pending_id}");
                }
                Err(e) => {
                    app.status = format!("error: {e}");
                }
            }
        }
    }
}
