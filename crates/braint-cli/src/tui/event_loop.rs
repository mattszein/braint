//! Event loop: terminal pump + WebSocket event wiring. No key logic lives here.

use std::time::Duration;

use super::app::App;
use super::input;
use super::layout;
use braint_api::BraintClient;
use braint_proto::{Entry, EntryChange, EntryKind, Hlc, ListActivityQuery, SearchQuery, WsEvent};
use crossterm::event::{Event, EventStream};
use futures::StreamExt;
use ratatui::{Terminal, backend::Backend};

pub async fn run<B: Backend>(
    terminal: &mut Terminal<B>,
    mut client: BraintClient,
) -> crate::error::Result<()> {
    let mut app = App::new();

    let mut ws_rx = client
        .subscribe_events()
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    // Initial snapshot: all entries for scratch panel.
    if let Ok(entries) = client
        .list_entries(&SearchQuery {
            limit: Some(200),
            ..Default::default()
        })
        .await
    {
        for entry in entries.into_iter().rev() {
            app.scratch.push(entry);
        }
        if !app.scratch.entries.is_empty() {
            app.scratch.list_state.select(Some(0));
        }
    }

    // Initial snapshot: last 100 activity rows.
    if let Ok(rows) = client
        .list_activity(&ListActivityQuery {
            limit: Some(100),
            before_seq: None,
        })
        .await
    {
        for row in rows {
            app.activity.push_record(&row, false);
        }
    }

    // Initial snapshot: all tasks for task cache + week panel + pool.
    if let Ok(entries) = client
        .list_entries(&SearchQuery {
            kind: Some(EntryKind::Task),
            limit: Some(200),
            ..Default::default()
        })
        .await
    {
        app.pool.load(&entries);
        app.week.load(entries.clone());
        for entry in entries.into_iter().rev() {
            app.tasks.entries.insert(0, entry);
        }
    }

    terminal
        .draw(|f| layout::render(&mut app, f))
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    let mut event_stream = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(33));

    loop {
        tokio::select! {
            Some(event_result) = event_stream.next() => {
                match event_result {
                    Ok(Event::Key(key))
                        if input::handle(&mut app, key, &mut client).await? =>
                    {
                        break;
                    }
                    Ok(Event::Key(_)) => {}
                    Err(_) => break,
                    _ => {}
                }
                terminal.draw(|f| layout::render(&mut app, f)).map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;
            }
            Some(ws_event) = ws_rx.recv() => {
                apply_ws_event(&mut app, ws_event);
                terminal.draw(|f| layout::render(&mut app, f)).map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;
            }
            _ = tick.tick() => {
                if !app.daemon_ok {
                    app.throbber_state.calc_next();
                }
                app.tick_status();
                terminal.draw(|f| layout::render(&mut app, f)).map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;
            }
        }
    }

    Ok(())
}

fn apply_ws_event(app: &mut App, event: WsEvent) {
    match event {
        WsEvent::EntryCreated { entry } => {
            app.scratch.on_change(EntryChange::Created, entry.clone());
            if entry.kind == EntryKind::Task {
                app.pool.on_change(EntryChange::Created, entry.clone());
                app.tasks.on_change(EntryChange::Created, entry.clone());
                app.week.on_change(EntryChange::Created, entry);
            }
        }
        WsEvent::EntryUpdated { entry } => {
            app.scratch.on_change(EntryChange::Updated, entry.clone());
            if entry.kind == EntryKind::Task {
                app.pool.on_change(EntryChange::Updated, entry.clone());
                app.tasks.on_change(EntryChange::Updated, entry.clone());
                app.week.on_change(EntryChange::Updated, entry);
            } else {
                app.pool.on_change(EntryChange::Deleted, entry.clone());
                app.tasks.on_change(EntryChange::Deleted, entry.clone());
                app.week.on_change(EntryChange::Deleted, entry);
            }
        }
        WsEvent::EntryDeleted { id, .. } => {
            let stub = Entry {
                id,
                kind: EntryKind::Idea,
                title: String::new(),
                body: String::new(),
                status: None,
                created_hlc: Hlc::default(),
                updated_hlc: Hlc::default(),
                deleted_at: None,
                tags: Vec::new(),
            };
            app.scratch.on_change(EntryChange::Deleted, stub.clone());
            app.pool.on_change(EntryChange::Deleted, stub.clone());
            app.tasks.on_change(EntryChange::Deleted, stub.clone());
            app.week.on_change(EntryChange::Deleted, stub);
        }
        WsEvent::Activity { record } => {
            app.activity.push_record(&record, true);
        }
        _ => {}
    }
}
