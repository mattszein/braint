//! Edit-buffer and tag-input key handling over typed `BraintClient`.

use crate::tui::app::App;
use braint_api::BraintClient;
use braint_core::normalize_tag;
use braint_proto::{TagPatchRequest, TaskStatus, UpdateEntryRequest};
use crossterm::event::{KeyCode, KeyEvent};

pub async fn handle_edit_buffer(app: &mut App, key: KeyEvent, client: &mut BraintClient) {
    match key.code {
        KeyCode::Esc => {
            app.edit_buffer = None;
        }
        KeyCode::Enter => {
            if let (Some(entry), Some(buf)) = (&app.detail_entry, app.edit_buffer.take()) {
                match client
                    .update_entry(
                        &entry.id.to_string(),
                        &UpdateEntryRequest {
                            title: Some(buf),
                            ..Default::default()
                        },
                    )
                    .await
                {
                    Ok(updated) => {
                        app.detail_entry = Some(updated);
                        app.set_status("updated");
                    }
                    Err(e) => {
                        app.set_status(format!("error: {e}"));
                    }
                }
                app.edit_buffer = None;
            }
        }
        KeyCode::Backspace => {
            if let Some(buf) = &mut app.edit_buffer {
                buf.pop();
            }
        }
        KeyCode::Char(c) => {
            if let Some(buf) = &mut app.edit_buffer {
                buf.push(c);
            }
        }
        _ => {}
    }
}

pub async fn handle_tag_input(app: &mut App, key: KeyEvent, client: &mut BraintClient) {
    match key.code {
        KeyCode::Esc => {
            app.tag_input = None;
        }
        KeyCode::Enter => {
            if let (Some(entry_id), Some(input)) = (
                app.detail_entry.as_ref().map(|e| e.id),
                app.tag_input.take(),
            ) {
                let normalized = normalize_tag_input(input.trim());
                let mut add = Vec::new();
                let mut status_update: Option<TaskStatus> = None;

                for tok in normalized.split_whitespace() {
                    if let Some(st) = tok.to_ascii_lowercase().strip_prefix("status:") {
                        if let Ok(parsed) = st.parse::<TaskStatus>() {
                            status_update = Some(parsed);
                        }
                    } else if let Some(norm) = normalize_tag(tok) {
                        add.push(norm);
                    }
                }

                let mut last_updated = None;
                if let Some(st) = status_update {
                    match client
                        .update_entry(
                            &entry_id.to_string(),
                            &UpdateEntryRequest {
                                status: Some(Some(st)),
                                ..Default::default()
                            },
                        )
                        .await
                    {
                        Ok(u) => last_updated = Some(u),
                        Err(e) => app.set_status(format!("error: {e}")),
                    }
                }
                if !add.is_empty() {
                    match client
                        .patch_tags(
                            &entry_id.to_string(),
                            &TagPatchRequest {
                                add,
                                remove: Vec::new(),
                            },
                        )
                        .await
                    {
                        Ok(u) => last_updated = Some(u),
                        Err(e) => app.set_status(format!("error: {e}")),
                    }
                }

                if let Some(u) = last_updated {
                    app.set_status(format!("tagged: {}", &u.id.to_string()[..8]));
                    app.detail_entry = Some(u);
                }
            }
            app.tag_input = None;
        }
        KeyCode::Backspace => {
            if let Some(buf) = &mut app.tag_input {
                buf.pop();
            }
        }
        KeyCode::Char(c) => {
            if let Some(buf) = &mut app.tag_input {
                buf.push(c);
            }
        }
        _ => {}
    }
}

pub async fn handle_tag_remove(app: &mut App, key: KeyEvent, client: &mut BraintClient) {
    let len = app.tag_remove_items.len();
    match key.code {
        KeyCode::Esc => {
            app.tag_remove_active = false;
            app.tag_remove_toggled.clear();
        }
        KeyCode::Char('j') | KeyCode::Down if len > 0 => {
            app.tag_remove_cursor = (app.tag_remove_cursor + 1) % len;
        }
        KeyCode::Char('k') | KeyCode::Up if len > 0 => {
            app.tag_remove_cursor = if app.tag_remove_cursor == 0 {
                len - 1
            } else {
                app.tag_remove_cursor - 1
            };
        }
        KeyCode::Char(' ') => {
            let idx = app.tag_remove_cursor;
            if app.tag_remove_toggled.contains(&idx) {
                app.tag_remove_toggled.remove(&idx);
            } else {
                app.tag_remove_toggled.insert(idx);
            }
        }
        KeyCode::Enter => {
            if !app.tag_remove_toggled.is_empty() {
                let toggled_tags: Vec<String> = app
                    .tag_remove_toggled
                    .iter()
                    .filter_map(|&i| app.tag_remove_items.get(i).cloned())
                    .collect();
                if let Some(entry) = &app.detail_entry {
                    match client
                        .patch_tags(
                            &entry.id.to_string(),
                            &TagPatchRequest {
                                add: Vec::new(),
                                remove: toggled_tags,
                            },
                        )
                        .await
                    {
                        Ok(updated) => {
                            app.set_status(format!("untagged: {}", &updated.id.to_string()[..8]));
                            app.tag_remove_items = App::build_tag_remove_items(&updated);
                            app.detail_entry = Some(updated);
                        }
                        Err(e) => {
                            app.set_status(format!("error: {e}"));
                        }
                    }
                }
            }
            app.tag_remove_active = false;
            app.tag_remove_toggled.clear();
        }
        _ => {}
    }
}

fn normalize_tag_input(raw: &str) -> String {
    const KNOWN_TAG_PREFIXES: &[&str] = &[
        "status:",
        "priority:",
        "when:",
        "due:",
        "scope:",
        "repeat:",
        "type:",
        "kind:",
        "project:",
    ];
    raw.split_whitespace()
        .map(|tok| {
            if tok.starts_with('#') || KNOWN_TAG_PREFIXES.iter().any(|p| tok.starts_with(p)) {
                tok.to_string()
            } else {
                format!("#{tok}")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
