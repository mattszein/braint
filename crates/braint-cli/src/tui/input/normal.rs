//! Normal-mode and footer-bar key handling driven by `KeyMap` and typed `BraintClient` calls.

use crate::config::write_focus;
use crate::tui::app::cache::SidebarKind;
use crate::tui::app::overlay::{
    AssignState, BatchTagState, CaptureState, DetailState, LinkCandidate, LinkState, Overlay,
    ReviewLens, ReviewState, TriageState,
};
use crate::tui::app::{App, FooterMode, MainTab, PaneFocus, SidebarFilter, WorkspaceView};
use crate::tui::effects::EffectId;
use crate::tui::theme::Theme;
use braint_api::BraintClient;
use braint_core::parse_verb;
use braint_proto::{
    EntryId, EntryKind, Hlc, IngestOutcome, IngestTextRequest, SearchQuery, TagPatchRequest,
    TaskStatus, UpdateEntryRequest,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Returns `true` if the application should quit.
pub async fn handle(
    app: &mut App,
    key: KeyEvent,
    client: &mut BraintClient,
) -> crate::error::Result<bool> {
    let km = app.keymap.clone();

    // Quit
    if km.quit.matches(key) {
        return Ok(true);
    }

    // Manual snapshot refresh (`Ctrl+r`)
    if key.code == KeyCode::Char('r') && key.modifiers.contains(KeyModifiers::CONTROL) {
        if crate::tui::event_loop::reload_snapshot(app, client).await {
            app.set_status("refreshed from daemon");
        }
        return Ok(false);
    }

    // Help
    if km.help.matches(key) {
        app.active_overlay = Some(Overlay::Help);
        if app.effects_enabled {
            app.pending_effects.push(EffectId::HelpOpen);
        }
        return Ok(false);
    }

    // Footer input modes
    if km.command.matches(key) {
        app.footer_mode = FooterMode::Command;
        app.command.clear();
        return Ok(false);
    }
    if km.search.matches(key) {
        app.footer_mode = FooterMode::Search;
        return Ok(false);
    }
    if km.tag_filter.matches(key) {
        app.footer_mode = FooterMode::TagFilter;
        return Ok(false);
    }

    // Quick Capture modal (`n` / `c`)
    if km.capture.matches(key)
        || (key.code == KeyCode::Char('c')
            && !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT))
    {
        open_quick_capture(app);
        return Ok(false);
    }

    // Interactive Scratch Triage (`T`)
    if km.triage.matches(key) {
        open_scratch_triage(app);
        return Ok(false);
    }

    // Focus Lens toggle (`f`)
    if km.focus.matches(key) {
        toggle_focus_lens(app);
        return Ok(false);
    }

    // Review completed tasks (`R`)
    if km.review.matches(key) {
        open_review_overlay(app, client).await;
        return Ok(false);
    }

    // Activity panel toggle (`A`)
    if km.activity.matches(key) {
        app.toggle_activity();
        return Ok(false);
    }

    // Scope filter cycle (`S`)
    if km.cycle_scope.matches(key) {
        app.cycle_scope_filter();
        return Ok(false);
    }

    // Week Planner toggle (`W`)
    if km.week.matches(key) {
        match app.view {
            WorkspaceView::Core => {
                app.view = WorkspaceView::WeekPlanner;
                app.pane_focus = PaneFocus::Pool;
            }
            WorkspaceView::WeekPlanner => {
                app.view = WorkspaceView::Core;
                app.pane_focus = PaneFocus::Main;
            }
        }
        app.ensure_cache();
        return Ok(false);
    }

    // Primary view tabs 1..3
    if km.tab_tasks.matches(key) {
        app.set_main_tab(MainTab::Tasks);
        return Ok(false);
    }
    if km.tab_notes.matches(key) {
        app.set_main_tab(MainTab::Notes);
        return Ok(false);
    }
    if km.tab_docs.matches(key) {
        app.set_main_tab(MainTab::Documents);
        return Ok(false);
    }

    // Pane switching (Tab / BackTab)
    if km.next_pane.matches(key) {
        app.cycle_pane(true);
        return Ok(false);
    }
    if km.prev_pane.matches(key) {
        app.cycle_pane(false);
        return Ok(false);
    }

    // Vim-style vertical navigation across every pane
    match key.code {
        KeyCode::Char('j') | KeyCode::Down => {
            app.nav_next_in_pane();
            return Ok(false);
        }
        KeyCode::Char('k') | KeyCode::Up => {
            app.nav_prev_in_pane();
            return Ok(false);
        }
        _ => {}
    }

    match app.view {
        WorkspaceView::Core => handle_core_action(app, key, client).await,
        WorkspaceView::WeekPlanner => handle_week_action(app, key, client).await,
    }

    Ok(false)
}

async fn handle_core_action(app: &mut App, key: KeyEvent, client: &mut BraintClient) {
    let km = app.keymap.clone();

    // Horizontal pane step or `]`/`[` tab cycle
    match key.code {
        KeyCode::Char('h') | KeyCode::Left if app.pane_focus != PaneFocus::Sidebar => {
            app.pane_focus = match app.pane_focus {
                PaneFocus::Main => PaneFocus::Sidebar,
                PaneFocus::Preview => PaneFocus::Main,
                other => other,
            };
            return;
        }
        KeyCode::Char('l') | KeyCode::Right
            if matches!(app.pane_focus, PaneFocus::Sidebar | PaneFocus::Activity) =>
        {
            app.pane_focus = PaneFocus::Main;
            return;
        }
        KeyCode::Char(']') => {
            app.set_main_tab(app.main_tab.next());
            return;
        }
        KeyCode::Char('[') => {
            app.set_main_tab(app.main_tab.prev());
            return;
        }
        _ => {}
    }

    // Sidebar Enter switches Scope, selects Project/Scratch filter, or toggles Category
    if app.pane_focus == PaneFocus::Sidebar {
        if key.code == KeyCode::Enter {
            app.ensure_cache();
            if let Some(idx) = app.sidebar_state.selected()
                && let Some(item) = app.cache.sidebar_items.get(idx).cloned()
            {
                match item.kind {
                    SidebarKind::ScopeHeader => {
                        app.cycle_scope_filter();
                    }
                    SidebarKind::Category(cat) => {
                        if app
                            .category_filter
                            .as_deref()
                            .is_some_and(|c| c.eq_ignore_ascii_case(&cat))
                        {
                            app.category_filter = None;
                            app.set_status("category filter cleared");
                        } else {
                            app.set_status(format!("category: {cat}"));
                            app.category_filter = Some(cat);
                        }
                        app.mark_dirty();
                    }
                    _ => {
                        if let Some(proj_filter) = item.to_project_filter() {
                            app.sidebar_filter = proj_filter;
                            app.mark_dirty();
                            app.pane_focus = PaneFocus::Main;
                        }
                    }
                }
            }
        }
        return;
    }

    // Multi-select toggle (`Space`)
    if km.select.matches(key) && app.main_tab != MainTab::Documents {
        app.toggle_multi_select_current();
        return;
    }

    // View-specific filter keys
    if app.main_tab == MainTab::Tasks && app.pane_focus == PaneFocus::Main {
        match key.code {
            KeyCode::Char('s') => {
                app.tasks_status_filter = app.tasks_status_filter.next();
                app.mark_dirty();
                return;
            }
            KeyCode::Char('w') => {
                app.tasks_date_filter = app.tasks_date_filter.next();
                app.mark_dirty();
                return;
            }
            _ => {}
        }
    }

    // Lifecycle batch/single actions
    if km.done.matches(key) {
        apply_batch_status(app, client, TaskStatus::Done).await;
        return;
    }
    if km.cancel.matches(key) {
        apply_batch_status(app, client, TaskStatus::Cancelled).await;
        return;
    }
    if km.block.matches(key) {
        apply_batch_status(app, client, TaskStatus::Blocked).await;
        return;
    }
    if km.doing.matches(key) {
        apply_batch_status(app, client, TaskStatus::Doing).await;
        return;
    }

    // Tag add (`+`) -> BatchTag overlay (single or batch)
    if km.tag_add.matches(key) {
        let ids = app.target_entry_ids_or_current();
        if !ids.is_empty() {
            app.active_overlay = Some(Overlay::BatchTag(BatchTagState {
                entry_ids: ids,
                input: String::new(),
            }));
        } else {
            app.set_status("select an entry first");
        }
        return;
    }

    // Delete (`D`) -> BatchDelete or DeleteDocumentConfirm
    if km.delete.matches(key) {
        if app.main_tab == MainTab::Documents && app.selected_ids.is_empty() {
            if let Some(doc) = app.selected_document().cloned() {
                app.active_overlay = Some(Overlay::DeleteDocumentConfirm {
                    id: doc.id,
                    title: doc.title,
                });
            }
        } else {
            let ids = app.target_entry_ids_or_current();
            if !ids.is_empty() {
                app.active_overlay = Some(Overlay::BatchDelete(ids));
            }
        }
        return;
    }

    // Link (`L`) -> Link overlay for Entry or Document
    if km.link.matches(key) {
        if let Some((from_id, from_title)) = app.selected_entity_for_link() {
            let targets = build_link_candidates(app, from_id, "");
            app.active_overlay = Some(Overlay::Link(LinkState {
                from_id,
                from_title,
                query: String::new(),
                target_cursor: 0,
                type_cursor: 0,
                targets,
            }));
        }
        return;
    }

    // Enter -> Entry Detail modal (or focus Preview pane when on Documents)
    if key.code == KeyCode::Enter {
        if app.main_tab == MainTab::Documents {
            app.pane_focus = PaneFocus::Preview;
        } else if let Some(entry) = app.selected_entry().cloned() {
            let links = client
                .list_links(&entry.id.to_string())
                .await
                .unwrap_or_default();
            app.active_overlay = Some(Overlay::Detail(DetailState::new(entry, links)));
            app.trigger_overlay_open();
        }
        return;
    }

    // Esc clears multi-selection, active filters, or returns focus to Main
    if key.code == KeyCode::Esc {
        if !app.selected_ids.is_empty() {
            app.selected_ids.clear();
            app.set_status("cleared selection");
        } else if !app.search_query.is_empty() || !app.tag_filter.is_empty() {
            app.search_query.clear();
            app.tag_filter.clear();
            app.mark_dirty();
        } else if app.pane_focus != PaneFocus::Main {
            app.pane_focus = PaneFocus::Main;
        }
    }
}

async fn handle_week_action(app: &mut App, key: KeyEvent, client: &mut BraintClient) {
    let km = app.keymap.clone();

    match key.code {
        KeyCode::Char('H') if key.modifiers.contains(KeyModifiers::SHIFT) => {
            app.week_offset -= 1;
            app.week_selected_row = None;
            app.mark_dirty();
            return;
        }
        KeyCode::Char('L') if key.modifiers.contains(KeyModifiers::SHIFT) => {
            app.week_offset += 1;
            app.week_selected_row = None;
            app.mark_dirty();
            return;
        }
        KeyCode::Esc => {
            app.view = WorkspaceView::Core;
            app.pane_focus = PaneFocus::Main;
            return;
        }
        _ => {}
    }

    match app.pane_focus {
        PaneFocus::Pool => match key.code {
            KeyCode::Char('a') => {
                if let Some(entry) = app.selected_entry().cloned() {
                    app.active_overlay = Some(Overlay::WeekAssign(AssignState {
                        entry_id: entry.id,
                        entry_title: entry.title,
                        day_cursor: app.week_selected_col,
                    }));
                }
            }
            KeyCode::Char('l') | KeyCode::Right => {
                app.pane_focus = PaneFocus::WeekGrid;
            }
            KeyCode::Enter => {
                if let Some(entry) = app.selected_entry().cloned() {
                    let links = client
                        .list_links(&entry.id.to_string())
                        .await
                        .unwrap_or_default();
                    app.active_overlay = Some(Overlay::Detail(DetailState::new(entry, links)));
                    app.trigger_overlay_open();
                }
            }
            _ => {}
        },
        PaneFocus::WeekGrid => {
            if km.done.matches(key) {
                apply_batch_status(app, client, TaskStatus::Done).await;
                return;
            }
            match key.code {
                KeyCode::Char('h') | KeyCode::Left => {
                    if app.week_selected_col > 0 {
                        app.week_selected_col -= 1;
                        let len = app.cache.week_columns[app.week_selected_col].len();
                        app.week_selected_row = if len == 0 { None } else { Some(0) };
                    } else {
                        app.pane_focus = PaneFocus::Pool;
                    }
                }
                KeyCode::Char('l') | KeyCode::Right => {
                    if app.week_selected_col < 6 {
                        app.week_selected_col += 1;
                        let len = app.cache.week_columns[app.week_selected_col].len();
                        app.week_selected_row = if len == 0 { None } else { Some(0) };
                    }
                }
                KeyCode::Char('r') => {
                    if let Some(entry) = app.selected_entry().cloned() {
                        let remove_when: Vec<String> = entry
                            .tags
                            .iter()
                            .filter(|t| t.starts_with("when:"))
                            .cloned()
                            .collect();
                        if !remove_when.is_empty() {
                            match client
                                .patch_tags(
                                    &entry.id.to_string(),
                                    &TagPatchRequest {
                                        add: Vec::new(),
                                        remove: remove_when,
                                    },
                                )
                                .await
                            {
                                Ok(updated) => {
                                    app.set_status(format!("unscheduled: {}", updated.id.short()));
                                    app.upsert_entry(updated);
                                }
                                Err(e) => {
                                    app.daemon_ok = false;
                                    app.set_status(format!("error: {e}"));
                                }
                            }
                        }
                    }
                }
                KeyCode::Enter => {
                    if let Some(entry) = app.selected_entry().cloned() {
                        let links = client
                            .list_links(&entry.id.to_string())
                            .await
                            .unwrap_or_default();
                        app.active_overlay = Some(Overlay::Detail(DetailState::new(entry, links)));
                        app.trigger_overlay_open();
                    }
                }
                _ => {}
            }
        }
        _ => {}
    }
}

pub async fn handle_footer_input(
    app: &mut App,
    key: KeyEvent,
    client: &mut BraintClient,
) -> crate::error::Result<bool> {
    match app.footer_mode {
        FooterMode::Command => match key.code {
            KeyCode::Esc => {
                app.footer_mode = FooterMode::Normal;
                app.command.clear();
            }
            KeyCode::Enter => {
                let cmd = app.command.trim().to_string();
                app.command.clear();
                app.footer_mode = FooterMode::Normal;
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
        },
        FooterMode::Search => match key.code {
            KeyCode::Esc => {
                app.footer_mode = FooterMode::Normal;
                app.search_query.clear();
                app.mark_dirty();
            }
            KeyCode::Enter => {
                app.footer_mode = FooterMode::Normal;
            }
            KeyCode::Backspace => {
                app.search_query.pop();
                app.mark_dirty();
            }
            KeyCode::Char(c) => {
                app.search_query.push(c);
                app.mark_dirty();
            }
            _ => {}
        },
        FooterMode::TagFilter => match key.code {
            KeyCode::Esc => {
                app.footer_mode = FooterMode::Normal;
                app.tag_filter.clear();
                app.mark_dirty();
            }
            KeyCode::Enter => {
                app.footer_mode = FooterMode::Normal;
            }
            KeyCode::Backspace => {
                app.tag_filter.pop();
                app.mark_dirty();
            }
            KeyCode::Char(c) => {
                app.tag_filter.push(c);
                app.mark_dirty();
            }
            _ => {}
        },
        FooterMode::Normal => {}
    }
    Ok(false)
}

pub fn open_quick_capture(app: &mut App) {
    let default_kind = match app.main_tab {
        MainTab::Tasks => EntryKind::Task,
        MainTab::Notes | MainTab::Documents => EntryKind::Note,
    };
    let default_scope = app.scope_filter.as_deref();
    let default_project = app.active_project_context();
    let default_category = app.category_filter.as_deref();
    let default_when = if default_kind == EntryKind::Task {
        "today"
    } else {
        ""
    };
    app.active_overlay = Some(Overlay::QuickCapture(CaptureState::new(
        default_kind,
        default_scope,
        default_project,
        default_category,
        default_when,
    )));
    app.trigger_overlay_open();
}

pub fn open_scratch_triage(app: &mut App) {
    app.ensure_cache();
    let queue: Vec<EntryId> = app
        .entries
        .iter()
        .filter(|e| e.first_project().is_none())
        .map(|e| e.id)
        .collect();
    if queue.is_empty() {
        app.set_status("Scratch is already clean — nothing untriaged!");
        return;
    }
    app.active_overlay = Some(Overlay::ScratchTriage(TriageState::new(queue)));
    app.trigger_overlay_open();
}

pub fn toggle_focus_lens(app: &mut App) {
    // When cursor is on a sidebar project, toggle Focus Lens on that project;
    // otherwise toggle between active project / current sidebar filter and clearing focus.
    let target_project = if app.pane_focus == PaneFocus::Sidebar {
        app.ensure_cache();
        app.sidebar_state
            .selected()
            .and_then(|i| app.cache.sidebar_items.get(i))
            .and_then(|item| match &item.kind {
                SidebarKind::Project(p) => Some(p.clone()),
                _ => None,
            })
    } else {
        match &app.sidebar_filter {
            SidebarFilter::Project(p) => Some(p.clone()),
            _ => app
                .selected_entry()
                .and_then(|e| e.first_project().map(ToString::to_string)),
        }
    };

    let new_focus = match (&app.focus_project, target_project) {
        (Some(cur), Some(tgt)) if cur.eq_ignore_ascii_case(&tgt) => None,
        (_, Some(tgt)) => Some(tgt),
        (Some(_), None) => None,
        (None, None) => {
            app.set_status("select a project in Sidebar to toggle Focus Lens");
            return;
        }
    };

    if let Err(e) = write_focus(new_focus.as_deref()) {
        app.set_status(format!("focus save error: {e}"));
    }

    match &new_focus {
        Some(p) => {
            app.sidebar_filter = SidebarFilter::Project(p.clone());
            app.set_status(format!("focus lens: project:{p} (pin:always visible)"));
        }
        None => {
            app.sidebar_filter = SidebarFilter::All;
            app.set_status("focus lens cleared");
        }
    }
    app.focus_project = new_focus;
    app.mark_dirty();
}

pub async fn open_review_overlay(app: &mut App, client: &mut BraintClient) {
    let lens = ReviewLens::default();
    let entries = fetch_review_entries(client, lens).await;
    app.active_overlay = Some(Overlay::Review(ReviewState { lens, entries }));
    app.trigger_overlay_open();
}

pub async fn fetch_review_entries(
    client: &BraintClient,
    lens: ReviewLens,
) -> Vec<braint_proto::Entry> {
    client
        .list_entries(&SearchQuery {
            kind: Some(EntryKind::Task),
            status: Some(TaskStatus::Done),
            since_hlc: Some(Hlc::pack(lens.since_ms(), 0)),
            ..Default::default()
        })
        .await
        .unwrap_or_default()
}

pub async fn apply_batch_status(app: &mut App, client: &mut BraintClient, status: TaskStatus) {
    let ids = app.target_entry_ids_or_current();
    if ids.is_empty() {
        app.set_status("no entry selected");
        return;
    }

    let total = ids.len();
    let mut updated_count = 0usize;
    for id in ids {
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
            Ok(updated) => {
                app.daemon_ok = true;
                app.upsert_entry(updated);
                updated_count += 1;
            }
            Err(e) => {
                app.daemon_ok = false;
                app.set_status(format!("error: {e}"));
                return;
            }
        }
    }
    if total > 1 {
        app.selected_ids.clear();
        app.set_status(format!("{updated_count} marked {}", status.as_str()));
    } else if updated_count == 1 {
        app.set_status(format!("marked {}", status.as_str()));
    }
}

pub fn build_link_candidates(
    app: &App,
    exclude_id: braint_proto::EntityId,
    query: &str,
) -> Vec<LinkCandidate> {
    let q = query.trim().to_ascii_lowercase();
    let mut candidates = Vec::new();
    for e in &app.entries {
        if e.id.0 == exclude_id.0 {
            continue;
        }
        if q.is_empty() || e.title.to_ascii_lowercase().contains(&q) {
            candidates.push(LinkCandidate {
                id: braint_proto::EntityId::from(e.id),
                badge: e.kind.as_str().to_string(),
                title: e.title.clone(),
            });
        }
        if candidates.len() >= 40 {
            return candidates;
        }
    }
    for d in &app.documents {
        if d.id.0 == exclude_id.0 {
            continue;
        }
        if q.is_empty()
            || d.title.to_ascii_lowercase().contains(&q)
            || d.uri.to_ascii_lowercase().contains(&q)
        {
            candidates.push(LinkCandidate {
                id: braint_proto::EntityId::from(d.id),
                badge: format!("doc:{}", d.provider),
                title: format!("{} ({})", d.title, d.uri),
            });
        }
        if candidates.len() >= 50 {
            break;
        }
    }
    candidates
}

async fn run_command(app: &mut App, client: &mut BraintClient, cmd: &str) -> bool {
    if cmd == "q" || cmd == "quit" {
        return true;
    }
    if cmd == "refresh" || cmd == "reload" {
        if crate::tui::event_loop::reload_snapshot(app, client).await {
            app.set_status("refreshed from daemon");
        }
        return false;
    }
    if cmd == "sync" {
        match client.sync_now().await {
            Ok(res) => {
                if let Ok(st) = client.sync_status().await {
                    app.sync_status = crate::tui::app::TuiSyncStatus {
                        connected_peers: st.connected_peers,
                        total_peers: st.total_peers,
                        syncing: st.syncing,
                        last_sync_ms: st.last_sync_ms,
                    };
                }
                let ok_count = res.results.iter().filter(|r| r.ok).count();
                app.set_status(format!(
                    "synced {}/{} peer(s): ↑{} ↓{}",
                    ok_count,
                    res.results.len(),
                    res.total_pushed,
                    res.total_pulled
                ));
            }
            Err(e) => {
                app.set_status(format!("sync error: {e}"));
            }
        }
        return false;
    }
    if let Some(theme_name) = cmd.strip_prefix("theme ") {
        let name = theme_name.trim();
        app.theme = Theme::from_name(name);
        app.set_status(format!("theme: {}", app.theme.name));
        return false;
    }
    if let Some(focus_arg) = cmd.strip_prefix("focus ") {
        let arg = focus_arg.trim();
        if arg.eq_ignore_ascii_case("clear") || arg == "none" {
            let _ = write_focus(None);
            app.focus_project = None;
            app.sidebar_filter = SidebarFilter::All;
            app.mark_dirty();
            app.set_status("focus lens cleared");
        } else if !arg.is_empty() {
            let norm = arg.to_ascii_lowercase();
            let _ = write_focus(Some(&norm));
            app.focus_project = Some(norm.clone());
            app.sidebar_filter = SidebarFilter::Project(norm.clone());
            app.mark_dirty();
            app.set_status(format!("focus lens: project:{norm}"));
        }
        return false;
    }

    match parse_verb(cmd) {
        Err(e) => {
            app.set_status(format!("error: {e}"));
        }
        Ok(_) => {
            let req = IngestTextRequest {
                text: cmd.to_string(),
                focus_project: app.focus_project.clone(),
            };
            match client.ingest(&req).await {
                Ok(IngestOutcome::Entry { entry }) => {
                    app.set_status(format!("captured: {}", entry.id.short()));
                    app.upsert_entry(entry);
                }
                Ok(IngestOutcome::Deleted { id, .. }) => {
                    app.set_status(format!("deleted: {}", id.short()));
                    app.remove_entry(id);
                }
                Ok(IngestOutcome::Linked { .. }) => {
                    app.set_status("linked");
                }
                Ok(IngestOutcome::Unlinked { .. }) => {
                    app.set_status("unlinked");
                }
                Ok(IngestOutcome::Noop) => {}
                Err(e) => {
                    app.daemon_ok = false;
                    app.set_status(format!("error: {e}"));
                }
            }
        }
    }
    false
}
