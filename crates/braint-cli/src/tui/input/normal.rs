//! Normal-mode and filter-mode key handling.

use crate::config::read_focus;
use crate::tui::app::{App, AppView, Mode, PanelFocus};
use crate::tui::effects::EffectId;
use braint_api::BraintClient;
use braint_core::parse_verb;
use braint_proto::{
    EntryId, EntryKind, IngestOutcome, IngestTextRequest, TagPatchRequest, TaskStatus,
    UpdateEntryRequest,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Returns `true` if the app should quit.
pub async fn handle(
    app: &mut App,
    key: KeyEvent,
    client: &mut BraintClient,
) -> crate::error::Result<bool> {
    // Global keys.
    match key.code {
        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            return Ok(true);
        }
        KeyCode::Char('?') => {
            app.mode = Mode::Help;
            app.pending_effects.push(EffectId::HelpOpen);
            return Ok(false);
        }
        KeyCode::Char(':') => {
            app.mode = Mode::Command;
            app.command.clear();
            return Ok(false);
        }
        KeyCode::Char('/') => {
            app.mode = Mode::Search;
            app.search_query.clear();
            return Ok(false);
        }
        KeyCode::Char('#') => {
            app.mode = Mode::TagFilter;
            app.tag_filter.clear();
            return Ok(false);
        }
        KeyCode::Char('*') => {
            app.mode = Mode::GlobalFilter;
            app.global_filter.clear();
            return Ok(false);
        }
        KeyCode::Char('R') => {
            app.review_open = true;
            super::overlay::load_review(app, client).await;
            return Ok(false);
        }
        KeyCode::Char('W') if key.modifiers.contains(KeyModifiers::SHIFT) => {
            match app.view {
                AppView::Inspector => {
                    app.view = AppView::WeekPlanner;
                    app.panel_focus = PanelFocus::Pool;
                }
                AppView::WeekPlanner => {
                    app.view = AppView::Inspector;
                    app.panel_focus = PanelFocus::Left;
                }
            }
            app.ensure_selection();
            trigger_focus_change(app);
            return Ok(false);
        }
        _ => {}
    }

    match app.view {
        AppView::Inspector => handle_inspector(app, key, client).await,
        AppView::WeekPlanner => handle_week_planner(app, key, client).await,
    }
}

async fn handle_inspector(
    app: &mut App,
    key: KeyEvent,
    client: &mut BraintClient,
) -> crate::error::Result<bool> {
    // Panel navigation (Ctrl+h/l/j/k).
    match key.code {
        KeyCode::Char('h') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            app.panel_focus = PanelFocus::Left;
            app.ensure_selection();
            trigger_focus_change(app);
            return Ok(false);
        }
        KeyCode::Char('l') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            app.panel_focus = PanelFocus::Today;
            app.ensure_selection();
            trigger_focus_change(app);
            return Ok(false);
        }
        KeyCode::Char('j')
            if key.modifiers.contains(KeyModifiers::CONTROL)
                && app.panel_focus == PanelFocus::Today =>
        {
            app.panel_focus = PanelFocus::Activity;
            trigger_focus_change(app);
            return Ok(false);
        }
        KeyCode::Char('k')
            if key.modifiers.contains(KeyModifiers::CONTROL)
                && app.panel_focus == PanelFocus::Activity =>
        {
            app.panel_focus = PanelFocus::Today;
            app.ensure_selection();
            trigger_focus_change(app);
            return Ok(false);
        }
        _ => {}
    }

    // Per-panel key dispatch.
    match app.panel_focus {
        PanelFocus::Left => match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                let count = app.left_panel_visible_count();
                app.scratch.next_filtered(count);
            }
            KeyCode::Char('k') | KeyCode::Up => {
                let count = app.left_panel_visible_count();
                app.scratch.prev_filtered(count);
            }
            KeyCode::Char(']') | KeyCode::Tab => {
                app.next_inspector_tab();
            }
            KeyCode::Char('[') | KeyCode::BackTab => {
                app.prev_inspector_tab();
            }
            KeyCode::Char('d') if left_cursor_is_todo(app) => {
                run_lifecycle_left(app, client, TaskStatus::Done).await;
            }
            KeyCode::Char('c') if left_cursor_is_todo(app) => {
                run_lifecycle_left(app, client, TaskStatus::Cancelled).await;
            }
            KeyCode::Char('b') if left_cursor_is_todo(app) => {
                run_lifecycle_left(app, client, TaskStatus::Blocked).await;
            }
            KeyCode::Enter => {
                let entry = {
                    let visible = app.left_panel_entries();
                    app.scratch
                        .list_state
                        .selected()
                        .and_then(|i| visible.get(i).copied())
                        .cloned()
                };
                if let Some(e) = entry {
                    app.detail_entry = Some(e);
                    app.delete_confirm = false;
                    app.edit_buffer = None;
                    app.pending_effects.push(EffectId::OverlayOpen);
                }
            }
            KeyCode::Esc => {
                app.search_query.clear();
                app.tag_filter.clear();
            }
            _ => {}
        },
        PanelFocus::Today => match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                app.tasks.nav_next_panel();
            }
            KeyCode::Char('k') | KeyCode::Up => {
                app.tasks.nav_prev_panel();
            }
            KeyCode::Char('s') => {
                app.tasks.status_filter = app.tasks.status_filter.next();
            }
            KeyCode::Char('w') => {
                app.tasks.date_filter = app.tasks.date_filter.next();
            }
            KeyCode::Char('d') => run_lifecycle_today(app, client, TaskStatus::Done).await,
            KeyCode::Char('c') => run_lifecycle_today(app, client, TaskStatus::Cancelled).await,
            KeyCode::Char('b') => run_lifecycle_today(app, client, TaskStatus::Blocked).await,
            KeyCode::Enter => {
                if let Some(entry) = app.tasks.panel_selected_entry() {
                    app.detail_entry = Some(entry.clone());
                    app.delete_confirm = false;
                    app.edit_buffer = None;
                    app.pending_effects.push(EffectId::OverlayOpen);
                }
            }
            KeyCode::Esc => {
                app.panel_focus = PanelFocus::Left;
                trigger_focus_change(app);
            }
            _ => {}
        },
        PanelFocus::Activity => match key.code {
            KeyCode::Char('j') | KeyCode::Down => app.activity.scroll_down(),
            KeyCode::Char('k') | KeyCode::Up => app.activity.scroll_up(),
            KeyCode::Esc => {
                app.panel_focus = PanelFocus::Left;
                trigger_focus_change(app);
            }
            _ => {}
        },
        _ => {}
    }

    Ok(false)
}

async fn handle_week_planner(
    app: &mut App,
    key: KeyEvent,
    client: &mut BraintClient,
) -> crate::error::Result<bool> {
    // Panel navigation (Ctrl+h/l).
    match key.code {
        KeyCode::Char('h') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            app.panel_focus = PanelFocus::Pool;
            app.ensure_selection();
            trigger_focus_change(app);
            return Ok(false);
        }
        KeyCode::Char('l') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            app.panel_focus = PanelFocus::WeekGrid;
            app.ensure_selection();
            trigger_focus_change(app);
            return Ok(false);
        }
        _ => {}
    }

    // Week rotation (Shift+H / Shift+L).
    match key.code {
        KeyCode::Char('H') if key.modifiers.contains(KeyModifiers::SHIFT) => {
            app.week.nav_prev_week();
            app.week.load(app.tasks.entries.to_vec());
            return Ok(false);
        }
        KeyCode::Char('L') if key.modifiers.contains(KeyModifiers::SHIFT) => {
            app.week.nav_next_week();
            app.week.load(app.tasks.entries.to_vec());
            return Ok(false);
        }
        _ => {}
    }

    match app.panel_focus {
        PanelFocus::Pool => match key.code {
            KeyCode::Char('j') | KeyCode::Down => app.pool.nav_next(),
            KeyCode::Char('k') | KeyCode::Up => app.pool.nav_prev(),
            KeyCode::Char('a') if app.pool.selected_entry().is_some() => {
                app.assign_mode = true;
                app.assign_day_cursor = app.week.selected_col;
            }
            KeyCode::Enter => {
                if let Some(entry) = app.pool.selected_entry() {
                    app.detail_entry = Some(entry.clone());
                    app.delete_confirm = false;
                    app.edit_buffer = None;
                    app.pending_effects.push(EffectId::OverlayOpen);
                }
            }
            KeyCode::Esc => {
                app.view = AppView::Inspector;
                app.panel_focus = PanelFocus::Left;
                trigger_focus_change(app);
            }
            _ => {}
        },
        PanelFocus::WeekGrid => match key.code {
            KeyCode::Char('h') | KeyCode::Left => app.week.nav_left(),
            KeyCode::Char('l') | KeyCode::Right => app.week.nav_right(),
            KeyCode::Char('j') | KeyCode::Down => app.week.nav_down(),
            KeyCode::Char('k') | KeyCode::Up => app.week.nav_up(),
            KeyCode::Char('r') => {
                if let Some(entry) = app.week.selected_entry() {
                    let date = app.week.selected_date();
                    match client
                        .patch_tags(
                            &entry.id.to_string(),
                            &TagPatchRequest {
                                add: Vec::new(),
                                remove: vec![format!("when:{date}")],
                            },
                        )
                        .await
                    {
                        Ok(updated) => {
                            app.set_status(format!("removed: {}", &updated.id.to_string()[..8]));
                        }
                        Err(e) => app.set_status(format!("error: {e}")),
                    }
                }
            }
            KeyCode::Enter => {
                if let Some(entry) = app.week.selected_entry() {
                    app.detail_entry = Some(entry.clone());
                    app.delete_confirm = false;
                    app.edit_buffer = None;
                    app.pending_effects.push(EffectId::OverlayOpen);
                }
            }
            KeyCode::Esc => {
                app.view = AppView::Inspector;
                app.panel_focus = PanelFocus::Left;
                trigger_focus_change(app);
            }
            _ => {}
        },
        _ => {}
    }

    Ok(false)
}

pub async fn handle_assign_mode(app: &mut App, key: KeyEvent, client: &mut BraintClient) {
    match key.code {
        KeyCode::Esc => {
            app.assign_mode = false;
        }
        KeyCode::Enter => {
            if let Some(entry) = app.pool.selected_entry() {
                let dates = crate::tui::panels::week::current_week_dates(app.week.week_offset);
                let date = dates
                    .get(app.assign_day_cursor)
                    .cloned()
                    .unwrap_or_default();
                match client
                    .patch_tags(
                        &entry.id.to_string(),
                        &TagPatchRequest {
                            add: vec![format!("when:{date}")],
                            remove: Vec::new(),
                        },
                    )
                    .await
                {
                    Ok(updated) => {
                        app.set_status(format!("assigned: {}", &updated.id.to_string()[..8]));
                    }
                    Err(e) => app.set_status(format!("error: {e}")),
                }
            }
            app.assign_mode = false;
        }
        KeyCode::Char('h') | KeyCode::Left if app.assign_day_cursor > 0 => {
            app.assign_day_cursor -= 1;
        }
        KeyCode::Char('l') | KeyCode::Right if app.assign_day_cursor < 6 => {
            app.assign_day_cursor += 1;
        }
        _ => {}
    }
}

pub async fn handle_command(
    app: &mut App,
    key: KeyEvent,
    client: &mut BraintClient,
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
            if !cmd.is_empty() && run_command(app, client, &cmd).await {
                return Ok(true);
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

pub fn handle_search(app: &mut App, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => {
            app.mode = Mode::Normal;
            app.search_query.clear();
        }
        KeyCode::Enter => {
            app.mode = Mode::Normal;
        }
        KeyCode::Backspace => {
            app.search_query.pop();
        }
        KeyCode::Char(c) => {
            app.search_query.push(c);
        }
        _ => {}
    }
}

pub fn handle_tag_filter(app: &mut App, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => {
            app.mode = Mode::Normal;
            app.tag_filter.clear();
        }
        KeyCode::Enter => {
            app.mode = Mode::Normal;
        }
        KeyCode::Backspace => {
            app.tag_filter.pop();
        }
        KeyCode::Char(c) => {
            app.tag_filter.push(c);
        }
        _ => {}
    }
}

pub fn handle_global_filter(app: &mut App, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => {
            app.global_filter.clear();
            app.mode = Mode::Normal;
        }
        KeyCode::Enter => {
            app.mode = Mode::Normal;
        }
        KeyCode::Backspace => {
            app.global_filter.pop();
        }
        KeyCode::Char(c) => {
            app.global_filter.push(c);
        }
        _ => {}
    }
}

fn trigger_focus_change(app: &mut App) {
    app.effects.cancel_unique_effect(EffectId::BorderGlow);
    app.pending_effects.push(EffectId::BorderGlow);
    app.pending_effects.push(EffectId::TitlePulse);
}

fn left_cursor_is_todo(app: &App) -> bool {
    let visible = app.left_panel_entries();
    app.scratch
        .list_state
        .selected()
        .and_then(|i| visible.get(i).copied())
        .map(|e| e.kind == EntryKind::Task)
        .unwrap_or(false)
}

async fn run_lifecycle_today(app: &mut App, client: &mut BraintClient, status: TaskStatus) {
    let entry_id = app.tasks.panel_selected_entry().map(|e| e.id);
    let id = match entry_id {
        Some(id) if !id.0.is_nil() => id,
        _ => {
            app.set_status("no task selected");
            return;
        }
    };
    send_status(app, client, id, status).await;
}

async fn run_lifecycle_left(app: &mut App, client: &mut BraintClient, status: TaskStatus) {
    let entry_id = {
        let visible = app.left_panel_entries();
        app.scratch
            .list_state
            .selected()
            .and_then(|i| visible.get(i).copied())
            .map(|e| e.id)
    };
    let id = match entry_id {
        Some(id) if !id.0.is_nil() => id,
        _ => {
            app.set_status("no entry selected");
            return;
        }
    };
    send_status(app, client, id, status).await;
}

pub async fn send_status(
    app: &mut App,
    client: &mut BraintClient,
    id: EntryId,
    status: TaskStatus,
) {
    match client
        .update_entry(
            &id.to_string(),
            &UpdateEntryRequest {
                status: Some(Some(status)),
                ..Default::default()
            },
        )
        .await
    {
        Ok(entry) => {
            app.set_status(format!(
                "{}: {}",
                status.as_str(),
                &entry.id.to_string()[..8]
            ));
        }
        Err(e) => {
            app.set_status(format!("error: {e}"));
        }
    }
}

async fn run_command(app: &mut App, client: &mut BraintClient, cmd: &str) -> bool {
    if cmd == "q" || cmd == "quit" {
        return true;
    }
    match parse_verb(cmd) {
        Err(e) => {
            app.set_status(format!("error: {e}"));
        }
        Ok(_) => {
            let req = IngestTextRequest {
                text: cmd.to_string(),
                focus_project: read_focus(),
            };
            match client.ingest(&req).await {
                Ok(IngestOutcome::Entry { entry }) => {
                    app.set_status(format!("captured: {}", &entry.id.to_string()[..8]));
                }
                Ok(IngestOutcome::Deleted { id, .. }) => {
                    app.set_status(format!("deleted: {}", &id.to_string()[..8]));
                }
                Ok(IngestOutcome::Linked { .. }) => {
                    app.set_status("linked");
                }
                Ok(IngestOutcome::Unlinked { .. }) => {
                    app.set_status("unlinked");
                }
                Ok(IngestOutcome::Noop) => {}
                Err(e) => {
                    app.set_status(format!("error: {e}"));
                }
            }
        }
    }
    false
}
