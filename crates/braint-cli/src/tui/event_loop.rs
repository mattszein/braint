//! Event loop: initial typed snapshot load, WS delta subscription, and on-demand preview refresh.

use std::collections::HashSet;
use std::time::Duration;

use super::app::App;
use super::app::cache::PreviewTarget;
use super::input;
use super::layout;
use super::utils::decode_doc_preview;
use braint_api::{BraintClient, WsStreamItem};
use braint_proto::{EntityId, ListActivityQuery, ListDocumentsQuery, SearchQuery, WsEvent};
use crossterm::event::{Event, EventStream};
use futures::StreamExt;
use ratatui::{Terminal, backend::Backend};

/// Reload entries, documents, sync status, and activity rows from `braintd`.
///
/// Returns `true` when the primary entries snapshot succeeds.
pub async fn reload_snapshot(app: &mut App, client: &BraintClient) -> bool {
    match client
        .list_entries(&SearchQuery {
            limit: Some(500),
            ..Default::default()
        })
        .await
    {
        Ok(entries) => {
            app.daemon_ok = true;
            app.load_entries(entries);
        }
        Err(e) => {
            app.daemon_ok = false;
            app.set_status(format!("daemon offline: {e}"));
            return false;
        }
    }

    if let Ok(docs) = client.list_documents(&ListDocumentsQuery::default()).await {
        app.load_documents(docs);
    }

    if let Ok(sync) = client.sync_status().await {
        app.sync_status = super::app::TuiSyncStatus {
            connected_peers: sync.connected_peers,
            total_peers: sync.total_peers,
            syncing: sync.syncing,
            last_sync_ms: sync.last_sync_ms,
        };
    }

    if let Ok(rows) = client
        .list_activity(&ListActivityQuery {
            limit: Some(100),
            before_seq: None,
        })
        .await
    {
        app.activity.replace_records(&rows);
    }

    app.preview.invalidate();
    true
}

pub async fn run<B: Backend>(
    terminal: &mut Terminal<B>,
    mut client: BraintClient,
    tui_cfg: crate::config::TuiConfig,
) -> crate::error::Result<()> {
    let mut app = App::with_config(&tui_cfg, crate::config::read_focus());

    let mut ws_rx = client
        .subscribe_events_with_status()
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    // Initial snapshot: entries, documents, sync status, activity.
    reload_snapshot(&mut app, &client).await;
    refresh_preview_if_needed(&mut app, &client).await;

    terminal
        .draw(|f| layout::render(&mut app, f))
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    let mut event_stream = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(33));

    loop {
        tokio::select! {
            Some(event_result) = event_stream.next() => {
                match event_result {
                    Ok(Event::Key(key)) => {
                        if input::handle(&mut app, key, &mut client).await? {
                            break;
                        }
                        app.ensure_cache();
                        refresh_preview_if_needed(&mut app, &client).await;
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
                terminal.draw(|f| layout::render(&mut app, f)).map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;
            }
            Some(ws_item) = ws_rx.recv() => {
                match ws_item {
                    WsStreamItem::Connected { reconnected } => {
                        if reconnected || !app.daemon_ok {
                            let ok = reload_snapshot(&mut app, &client).await;
                            app.ensure_cache();
                            refresh_preview_if_needed(&mut app, &client).await;
                            if ok {
                                app.set_status("reconnected to braintd — refreshed");
                            }
                        } else {
                            app.daemon_ok = true;
                        }
                    }
                    WsStreamItem::Disconnected => {
                        app.daemon_ok = false;
                        app.set_status("daemon disconnected — reconnecting...");
                    }
                    WsStreamItem::Event(ws_event) => {
                        app.daemon_ok = true;
                        apply_ws_event(&mut app, ws_event);
                        app.ensure_cache();
                        refresh_preview_if_needed(&mut app, &client).await;
                    }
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

pub fn apply_ws_event(app: &mut App, event: WsEvent) {
    match event {
        WsEvent::EntryCreated { entry } | WsEvent::EntryUpdated { entry } => {
            app.upsert_entry(entry);
        }
        WsEvent::EntryDeleted { id, .. } => {
            app.remove_entry(id);
        }
        WsEvent::DocRefUpserted { doc } => {
            app.upsert_document(doc);
        }
        WsEvent::DocRefDeleted { id, .. } => {
            app.remove_document(id);
        }
        WsEvent::LinkAdded { link } | WsEvent::LinkRemoved { link } => {
            let match_target = match app.preview.target {
                PreviewTarget::Entry(id) => link.from.0 == id.0 || link.to.0 == id.0,
                PreviewTarget::Document(id) => link.from.0 == id.0 || link.to.0 == id.0,
                PreviewTarget::None => false,
            };
            if match_target {
                app.preview.invalidate();
            }
        }
        WsEvent::Activity { record } => {
            app.activity.push_record(&record, true);
        }
        WsEvent::SyncStatus {
            connected_peers,
            total_peers,
            syncing,
            last_sync_ms,
        } => {
            app.sync_status = super::app::TuiSyncStatus {
                connected_peers,
                total_peers,
                syncing,
                last_sync_ms,
            };
        }
    }
}

async fn refresh_preview_if_needed(app: &mut App, client: &BraintClient) {
    if !app.needs_preview_refresh() {
        return;
    }
    let desired = app.desired_preview_target();
    app.preview.target = desired;
    app.preview.dirty = false;
    app.preview.scroll = 0;
    app.preview.links.clear();
    app.preview.linked_doc_snippets.clear();
    app.preview.doc_content_lines.clear();
    app.preview.doc_is_binary = false;
    app.preview.error = None;

    match desired {
        PreviewTarget::None => {}
        PreviewTarget::Entry(entry_id) => {
            if let Ok(links) = client.list_links(&entry_id.to_string()).await {
                let entry_projects: Vec<String> = app
                    .entries
                    .iter()
                    .find(|e| e.id == entry_id)
                    .map(|e| {
                        e.projects()
                            .into_iter()
                            .map(|s| s.to_ascii_lowercase())
                            .collect()
                    })
                    .unwrap_or_default();

                let self_eid = EntityId::from(entry_id);
                let mut doc_snippets = Vec::new();
                for l in &links {
                    let other_id = if l.from == self_eid { l.to } else { l.from };
                    if let Some(doc) = app.documents.iter().find(|d| d.id.0 == other_id.0).cloned()
                    {
                        if !entry_projects.is_empty() {
                            let set = app.doc_linked_projects.entry(doc.id).or_default();
                            for p in &entry_projects {
                                set.insert(p.clone());
                            }
                            app.mark_dirty();
                        }
                        let snippet = doc.summary.clone();
                        doc_snippets.push((doc, snippet));
                    }
                }
                app.preview.links = links;
                app.preview.linked_doc_snippets = doc_snippets;
            }
        }
        PreviewTarget::Document(doc_id) => {
            match client.get_document_content(&doc_id.to_string()).await {
                Ok(resp) => {
                    let (lines, is_bin) = decode_doc_preview(&resp);
                    app.preview.doc_content_lines = lines;
                    app.preview.doc_is_binary = is_bin;
                }
                Err(e) => {
                    app.preview.error = Some(e.to_string());
                }
            }
            if let Ok(links) = client.list_document_links(&doc_id.to_string()).await {
                let doc_eid = EntityId::from(doc_id);
                let mut proj_set = HashSet::new();
                for l in &links {
                    let other_id = if l.from == doc_eid { l.to } else { l.from };
                    if let Some(entry) = app.entries.iter().find(|e| e.id.0 == other_id.0) {
                        for p in entry.projects() {
                            proj_set.insert(p.to_ascii_lowercase());
                        }
                    }
                }
                if !proj_set.is_empty() {
                    app.doc_linked_projects.insert(doc_id, proj_set);
                    app.mark_dirty();
                }
                app.preview.links = links;
            }
        }
    }
}
