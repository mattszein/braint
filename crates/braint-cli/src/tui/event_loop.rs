//! Event loop: terminal pump + subscription wiring. No key logic lives here.

use std::time::Duration;

use super::app::App;
use super::input;
use super::layout;
use braint_client::Client;
use braint_proto::{
    ActivityNotification, EntryChangeNotification, EntryFilter, EntryKind, JsonRpcNotification,
    ListActivityRequest, ListActivityResponse, ListRequest, ListResponse, METHOD_LIST,
    METHOD_LIST_ACTIVITY, METHOD_NOTIFY_ACTIVITY, SubscribeRequest, SubscriptionTopic,
};
use crossterm::event::{Event, EventStream};
use futures::StreamExt;
use ratatui::{Terminal, backend::Backend};

pub async fn run<B: Backend>(
    terminal: &mut Terminal<B>,
    mut client: Client,
) -> crate::error::Result<()> {
    let mut app = App::new();

    // Subscription 1: all entries — feeds scratch panel.
    let (_sub_id, mut events_rx) = client
        .subscribe(&SubscribeRequest {
            topic: SubscriptionTopic::Scratch,
            filter: EntryFilter::default(),
        })
        .await
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    // Subscription 2: tasks only — feeds task cache + week panel.
    let (_tasks_sub_id, mut tasks_rx) = client
        .subscribe(&SubscribeRequest {
            topic: SubscriptionTopic::Scratch,
            filter: EntryFilter {
                kind: Some(EntryKind::Task),
                ..Default::default()
            },
        })
        .await
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    // Subscription 3: activity log.
    let (_activity_sub_id, mut activity_rx) = client
        .subscribe(&SubscribeRequest {
            topic: SubscriptionTopic::RecentActivity,
            filter: EntryFilter::default(),
        })
        .await
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    // Initial snapshot: all entries for scratch panel.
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
        if !app.scratch.entries.is_empty() {
            app.scratch.list_state.select(Some(0));
        }
    }

    // Initial snapshot: last 100 activity rows.
    if let Ok(resp) = client
        .send::<ListActivityRequest, ListActivityResponse>(
            METHOD_LIST_ACTIVITY,
            &ListActivityRequest { limit: Some(100) },
        )
        .await
    {
        for row in resp.rows.into_iter().rev() {
            app.activity.push_notification(&row, false);
        }
    }

    // Initial snapshot: all tasks for task cache + week panel + pool.
    if let Ok(resp) = client
        .send::<ListRequest, ListResponse>(
            METHOD_LIST,
            &ListRequest {
                filter: EntryFilter {
                    kind: Some(EntryKind::Task),
                    ..Default::default()
                },
                limit: Some(200),
            },
        )
        .await
    {
        app.pool.load(&resp.entries);
        app.week.load(resp.entries.clone());
        for entry in resp.entries.into_iter().rev() {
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
            Some(bytes) = events_rx.recv() => {
                if let Ok(notif) = serde_json::from_slice::<JsonRpcNotification<EntryChangeNotification>>(&bytes) {
                    app.scratch.on_change(notif.params.change, notif.params.entry.clone());
                }
                terminal.draw(|f| layout::render(&mut app, f)).map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;
            }
            Some(bytes) = tasks_rx.recv() => {
                if let Ok(notif) = serde_json::from_slice::<JsonRpcNotification<EntryChangeNotification>>(&bytes) {
                    app.pool.on_change(notif.params.change, notif.params.entry.clone());
                    app.tasks.on_change(notif.params.change, notif.params.entry.clone());
                    app.week.on_change(notif.params.change, notif.params.entry);
                }
                terminal.draw(|f| layout::render(&mut app, f)).map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;
            }
            Some(bytes) = activity_rx.recv() => {
                if let Ok(notif) = serde_json::from_slice::<JsonRpcNotification<ActivityNotification>>(&bytes)
                    && notif.method == METHOD_NOTIFY_ACTIVITY
                {
                    app.activity.push_notification(&notif.params, true);
                }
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
