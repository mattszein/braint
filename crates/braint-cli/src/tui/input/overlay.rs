//! Overlay key handling (detail, delete-confirm, review).

use crate::tui::app::{App, ReviewLens};
use braint_api::Client;
use braint_proto::{
    EntryFilter, EntryKind, IngestRequest, LinkDirection, LinkRequest, LinkResponse, ListRequest,
    ListResponse, METHOD_INGEST, METHOD_LINK, METHOD_LIST, Source, TaskStatus,
};
use crossterm::event::{KeyCode, KeyEvent};

pub async fn handle_detail(
    app: &mut App,
    key: KeyEvent,
    client: &mut Client,
) -> crate::error::Result<()> {
    let is_todo = app
        .detail_entry
        .as_ref()
        .map(|e| e.kind == braint_proto::EntryKind::Task)
        .unwrap_or(false);

    match key.code {
        KeyCode::Esc => {
            app.detail_entry = None;
            app.delete_confirm = false;
            app.edit_buffer = None;
        }
        KeyCode::Char('D') => {
            app.delete_confirm = true;
        }
        KeyCode::Char('e') => {
            if let Some(entry) = &app.detail_entry {
                app.edit_buffer = Some(entry.title.clone());
            }
        }
        KeyCode::Char('d') if is_todo => {
            run_lifecycle_on_detail(app, client, "done").await;
        }
        KeyCode::Char('c') if is_todo => {
            run_lifecycle_on_detail(app, client, "cancel").await;
        }
        KeyCode::Char('b') if is_todo => {
            run_lifecycle_on_detail(app, client, "block").await;
        }
        KeyCode::Char('+') => {
            app.tag_input = Some(String::new());
        }
        KeyCode::Char('-') => {
            if let Some(entry) = &app.detail_entry {
                app.tag_remove_items = App::build_tag_remove_items(entry);
                app.tag_remove_active = true;
                app.tag_remove_cursor = 0;
                app.tag_remove_toggled.clear();
            }
        }
        KeyCode::Char('K') => {
            cycle_kind_on_detail(app, client).await;
        }
        KeyCode::Char('L') => {
            app.link_overlay_open = true;
            app.link_target_query.clear();
            app.link_target_cursor = 0;
            app.link_type_cursor = 0;
        }
        _ => {}
    }
    Ok(())
}

pub async fn handle_delete_confirm(app: &mut App, key: KeyEvent, client: &mut Client) {
    match key.code {
        KeyCode::Char('y') => {
            if let Some(entry) = app.detail_entry.take() {
                let text = format!("delete {}", entry.id);
                let req = IngestRequest {
                    text,
                    source: Source::Cli,
                };
                match client
                    .send::<IngestRequest, braint_proto::IngestResponse>(METHOD_INGEST, &req)
                    .await
                {
                    Ok(_) => app.set_status("deleted"),
                    Err(e) => app.set_status(format!("error: {e}")),
                }
            }
            app.delete_confirm = false;
        }
        KeyCode::Char('n') | KeyCode::Esc => {
            app.delete_confirm = false;
        }
        _ => {}
    }
}

pub async fn handle_review(app: &mut App, key: KeyEvent, client: &mut Client) {
    match key.code {
        KeyCode::Esc => {
            app.review_open = false;
        }
        KeyCode::Char('D') => {
            app.review_lens = ReviewLens::Day;
            load_review(app, client).await;
        }
        KeyCode::Char('W') => {
            app.review_lens = ReviewLens::Week;
            load_review(app, client).await;
        }
        KeyCode::Char('M') => {
            app.review_lens = ReviewLens::Month;
            load_review(app, client).await;
        }
        KeyCode::Char('Q') => {
            app.review_lens = ReviewLens::Quarter;
            load_review(app, client).await;
        }
        KeyCode::Char('Y') => {
            app.review_lens = ReviewLens::Year;
            load_review(app, client).await;
        }
        _ => {}
    }
}

pub async fn load_review(app: &mut App, client: &mut Client) {
    let since = app.review_lens.since_ms();
    if let Ok(resp) = client
        .send::<ListRequest, ListResponse>(
            METHOD_LIST,
            &ListRequest {
                filter: EntryFilter {
                    kind: Some(EntryKind::Task),
                    status: Some(TaskStatus::Done),
                    since_ms: Some(since),
                    ..Default::default()
                },
                limit: None,
            },
        )
        .await
    {
        app.review_entries = resp.entries;
    }
}

pub async fn handle_link_overlay(app: &mut App, key: KeyEvent, client: &mut Client) {
    let detail_id = app.detail_entry.as_ref().map(|e| e.id);
    let query = app.link_target_query.to_lowercase();
    let candidates: Vec<_> = app
        .scratch
        .entries
        .iter()
        .filter(|e| Some(e.id) != detail_id)
        .filter(|e| query.is_empty() || e.title.to_lowercase().contains(&query))
        .collect();

    match key.code {
        KeyCode::Esc => {
            app.link_overlay_open = false;
            app.link_target_query.clear();
            app.link_target_cursor = 0;
            app.link_type_cursor = 0;
        }
        KeyCode::Enter => {
            if let (Some(from), Some(to_entry)) = (
                app.detail_entry.as_ref().map(|e| e.id),
                candidates.get(app.link_target_cursor),
            ) {
                let dir = [
                    LinkDirection::RelatesTo,
                    LinkDirection::ParentOf,
                    LinkDirection::ChildOf,
                    LinkDirection::Blocks,
                    LinkDirection::BlockedBy,
                ]
                .get(app.link_type_cursor)
                .copied()
                .unwrap_or(LinkDirection::RelatesTo);
                let (link_type, swap) = dir.to_canonical();
                let (req_from, req_to) = if swap {
                    (to_entry.id, from)
                } else {
                    (from, to_entry.id)
                };
                let req = LinkRequest {
                    from: req_from,
                    to: req_to,
                    link_type,
                };
                match client
                    .send::<LinkRequest, LinkResponse>(METHOD_LINK, &req)
                    .await
                {
                    Ok(_) => app.set_status(format!("linked to {}", &to_entry.id.to_string()[..8])),
                    Err(e) => app.set_status(format!("error: {e}")),
                }
            }
            app.link_overlay_open = false;
            app.link_target_query.clear();
            app.link_target_cursor = 0;
            app.link_type_cursor = 0;
        }
        KeyCode::Char('j') | KeyCode::Down if !candidates.is_empty() => {
            app.link_target_cursor = (app.link_target_cursor + 1) % candidates.len();
        }
        KeyCode::Char('k') | KeyCode::Up if !candidates.is_empty() => {
            app.link_target_cursor = if app.link_target_cursor == 0 {
                candidates.len() - 1
            } else {
                app.link_target_cursor - 1
            };
        }
        KeyCode::Char('l') | KeyCode::Right => {
            app.link_type_cursor = (app.link_type_cursor + 1) % 5;
        }
        KeyCode::Char('h') | KeyCode::Left => {
            app.link_type_cursor = if app.link_type_cursor == 0 {
                4
            } else {
                app.link_type_cursor - 1
            };
        }
        KeyCode::Backspace => {
            app.link_target_query.pop();
            app.link_target_cursor = 0;
        }
        KeyCode::Char(c) => {
            app.link_target_query.push(c);
            app.link_target_cursor = 0;
        }
        _ => {}
    }
}

async fn run_lifecycle_on_detail(app: &mut App, client: &mut Client, verb: &str) {
    let entry_id = app.detail_entry.as_ref().map(|e| e.id);
    let id = match entry_id {
        Some(id) if !id.0.is_nil() => id,
        _ => {
            app.set_status("no entry in detail");
            return;
        }
    };
    super::normal::send_lifecycle(app, client, verb, id).await;
}

async fn cycle_kind_on_detail(app: &mut App, client: &mut Client) {
    let (id, current_kind) = match &app.detail_entry {
        Some(e) => (e.id, e.kind),
        None => return,
    };
    let new_kind = next_kind(current_kind);
    let text = format!("retype {} {}", id, kind_str(new_kind));
    let req = IngestRequest {
        text,
        source: Source::Cli,
    };
    match client
        .send::<IngestRequest, braint_proto::IngestResponse>(METHOD_INGEST, &req)
        .await
    {
        Ok(braint_proto::IngestResponse::Committed { entry_id, .. }) => {
            app.set_status(format!("retyped: {}", &entry_id.to_string()[..8]));
            if let Some(e) = &mut app.detail_entry {
                e.kind = new_kind;
            }
        }
        Err(e) => {
            app.set_status(format!("error: {e}"));
        }
    }
}

fn next_kind(kind: braint_proto::EntryKind) -> braint_proto::EntryKind {
    match kind {
        braint_proto::EntryKind::Idea => braint_proto::EntryKind::Task,
        braint_proto::EntryKind::Task => braint_proto::EntryKind::Note,
        braint_proto::EntryKind::Note => braint_proto::EntryKind::Idea,
    }
}

fn kind_str(kind: braint_proto::EntryKind) -> &'static str {
    match kind {
        braint_proto::EntryKind::Idea => "idea",
        braint_proto::EntryKind::Task => "task",
        braint_proto::EntryKind::Note => "note",
    }
}
