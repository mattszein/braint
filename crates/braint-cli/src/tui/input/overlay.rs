//! Overlay key handling (detail, delete-confirm, review, link) over typed `BraintClient`.

use crate::tui::app::{App, ReviewLens};
use braint_api::BraintClient;
use braint_proto::{
    CreateLinkRequest, EntityId, EntryKind, Hlc, LinkDirection, SearchQuery, TaskStatus,
    UpdateEntryRequest,
};
use crossterm::event::{KeyCode, KeyEvent};

pub async fn handle_detail(
    app: &mut App,
    key: KeyEvent,
    client: &mut BraintClient,
) -> crate::error::Result<()> {
    let is_todo = app
        .detail_entry
        .as_ref()
        .map(|e| e.kind == EntryKind::Task)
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
            run_lifecycle_on_detail(app, client, TaskStatus::Done).await;
        }
        KeyCode::Char('c') if is_todo => {
            run_lifecycle_on_detail(app, client, TaskStatus::Cancelled).await;
        }
        KeyCode::Char('b') if is_todo => {
            run_lifecycle_on_detail(app, client, TaskStatus::Blocked).await;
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

pub async fn handle_delete_confirm(app: &mut App, key: KeyEvent, client: &mut BraintClient) {
    match key.code {
        KeyCode::Char('y') => {
            if let Some(entry) = app.detail_entry.take() {
                match client.delete_entry(&entry.id.to_string()).await {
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

pub async fn handle_review(app: &mut App, key: KeyEvent, client: &mut BraintClient) {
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

pub async fn load_review(app: &mut App, client: &mut BraintClient) {
    let since_ms = app.review_lens.since_ms();
    if let Ok(entries) = client
        .list_entries(&SearchQuery {
            kind: Some(EntryKind::Task),
            status: Some(TaskStatus::Done),
            since_hlc: Some(Hlc::pack(since_ms, 0)),
            ..Default::default()
        })
        .await
    {
        app.review_entries = entries;
    }
}

pub async fn handle_link_overlay(app: &mut App, key: KeyEvent, client: &mut BraintClient) {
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
                let direction = [
                    LinkDirection::RelatesTo,
                    LinkDirection::ParentOf,
                    LinkDirection::ChildOf,
                    LinkDirection::Blocks,
                    LinkDirection::BlockedBy,
                ]
                .get(app.link_type_cursor)
                .copied()
                .unwrap_or(LinkDirection::RelatesTo);

                match client
                    .add_link(&CreateLinkRequest {
                        from: EntityId::from(from),
                        to: EntityId::from(to_entry.id),
                        direction,
                    })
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

async fn run_lifecycle_on_detail(app: &mut App, client: &mut BraintClient, status: TaskStatus) {
    let entry_id = app.detail_entry.as_ref().map(|e| e.id);
    let Some(id) = entry_id.filter(|id| !id.0.is_nil()) else {
        app.set_status("no entry in detail");
        return;
    };
    super::normal::send_status(app, client, id, status).await;
    if let Ok(updated) = client.get_entry(&id.to_string()).await {
        app.detail_entry = Some(updated);
    }
}

async fn cycle_kind_on_detail(app: &mut App, client: &mut BraintClient) {
    let (id, current_kind) = match &app.detail_entry {
        Some(e) => (e.id, e.kind),
        None => return,
    };
    let new_kind = next_kind(current_kind);
    let new_status = if new_kind == EntryKind::Task {
        Some(Some(TaskStatus::Open))
    } else {
        Some(None)
    };
    match client
        .update_entry(
            &id.to_string(),
            &UpdateEntryRequest {
                kind: Some(new_kind),
                status: new_status,
                ..Default::default()
            },
        )
        .await
    {
        Ok(updated) => {
            app.set_status(format!("retyped: {}", &updated.id.to_string()[..8]));
            app.detail_entry = Some(updated);
        }
        Err(e) => {
            app.set_status(format!("error: {e}"));
        }
    }
}

fn next_kind(kind: EntryKind) -> EntryKind {
    match kind {
        EntryKind::Idea => EntryKind::Task,
        EntryKind::Task => EntryKind::Note,
        EntryKind::Note => EntryKind::Idea,
    }
}
