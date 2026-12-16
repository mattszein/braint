//! Edit-buffer and tag-input key handling.

use crate::tui::app::App;
use braint_client::Client;
use braint_core::parse_verb;
use braint_proto::{IngestRequest, METHOD_INGEST, Source};
use crossterm::event::{KeyCode, KeyEvent};

pub async fn handle_edit_buffer(app: &mut App, key: KeyEvent, client: &mut Client) {
    match key.code {
        KeyCode::Esc => {
            app.edit_buffer = None;
        }
        KeyCode::Enter => {
            if let (Some(entry), Some(buf)) = (&app.detail_entry, app.edit_buffer.take()) {
                let text = format!("update {} -- {}", entry.id, buf);
                let req = IngestRequest {
                    text,
                    source: Source::Cli,
                };
                match client
                    .send::<IngestRequest, braint_proto::IngestResponse>(METHOD_INGEST, &req)
                    .await
                {
                    Ok(braint_proto::IngestResponse::Committed { body, .. }) => {
                        if let Some(e) = &mut app.detail_entry {
                            e.body = body.clone();
                        }
                        app.set_status("updated");
                    }
                    Ok(_) => {}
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

pub async fn handle_tag_input(app: &mut App, key: KeyEvent, client: &mut Client) {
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
                if !normalized.is_empty() {
                    let text = format!("tag {entry_id} {normalized}");
                    let req = IngestRequest {
                        text: text.clone(),
                        source: Source::Cli,
                    };
                    match client
                        .send::<IngestRequest, braint_proto::IngestResponse>(METHOD_INGEST, &req)
                        .await
                    {
                        Ok(braint_proto::IngestResponse::Committed { entry_id: eid, .. }) => {
                            app.set_status(format!("tagged: {}", &eid.to_string()[..8]));
                            if let (Ok(inv), Some(e)) =
                                (parse_verb(&text), app.detail_entry.as_mut())
                            {
                                for new_tag in &inv.tags.principal {
                                    let prefix = new_tag.prefix();
                                    e.tags.principal.retain(|t| t.prefix() != prefix);
                                    e.tags.principal.push(new_tag.clone());
                                }
                                for new_free in &inv.tags.free {
                                    if !e.tags.free.contains(new_free) {
                                        e.tags.free.push(new_free.clone());
                                    }
                                }
                                if inv.project.is_some() {
                                    e.project = inv.project;
                                }
                            }
                        }
                        Ok(_) => {}
                        Err(e) => {
                            app.set_status(format!("error: {e}"));
                        }
                    }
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

pub async fn handle_tag_remove(app: &mut App, key: KeyEvent, client: &mut Client) {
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
                    let tags_str = toggled_tags.join(" ");
                    let text = format!("untag {} {}", entry.id, tags_str);
                    let req = IngestRequest {
                        text,
                        source: Source::Cli,
                    };
                    match client
                        .send::<IngestRequest, braint_proto::IngestResponse>(METHOD_INGEST, &req)
                        .await
                    {
                        Ok(braint_proto::IngestResponse::Committed { entry_id, .. }) => {
                            app.set_status(format!("untagged: {}", &entry_id.to_string()[..8]));
                            if let Some(e) = &mut app.detail_entry {
                                let toggled_set: std::collections::HashSet<String> =
                                    toggled_tags.iter().cloned().collect();
                                if e.project.as_ref().is_some_and(|p| {
                                    toggled_set.contains(&format!("project:{}", p.0))
                                }) {
                                    e.project = None;
                                }
                                e.tags.principal.retain(|t| {
                                    !toggled_set.contains(&format!("{}:{}", t.prefix(), t.value()))
                                });
                                e.tags
                                    .free
                                    .retain(|f| !toggled_set.contains(&format!("#{f}")));
                                app.tag_remove_items = App::build_tag_remove_items(e);
                            }
                        }
                        Ok(_) => {}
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
