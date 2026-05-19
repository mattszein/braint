//! Event loop: multiplexes crossterm keyboard events and subscription notifications.

use std::time::Duration;

use super::app::{App, AppView, Mode, PanelFocus};
use super::effects::EffectId;
use braint_client::Client;
use braint_core::parse_verb;
use braint_proto::{
    ActivityNotification, EntryChangeNotification, EntryFilter, EntryKind, IngestRequest,
    JsonRpcNotification, ListActivityRequest, ListActivityResponse, ListRequest, ListResponse,
    METHOD_INGEST, METHOD_LIST, METHOD_LIST_ACTIVITY, METHOD_NOTIFY_ACTIVITY, Source,
    SubscribeRequest, SubscriptionTopic,
};
use crossterm::event::{Event, EventStream, KeyCode, KeyModifiers};
use futures::StreamExt;
use ratatui::{Terminal, backend::Backend};


pub async fn run<B: Backend>(
    terminal: &mut Terminal<B>,
    mut client: Client,
) -> crate::error::Result<()> {
    let mut app = App::new();

    // Subscription 1: all entries (Scratch topic) — feeds scratch panel + scratch events.
    let (_sub_id, mut events_rx) = client
        .subscribe(&SubscribeRequest {
            topic: SubscriptionTopic::Scratch,
            filter: EntryFilter::default(),
        })
        .await
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    // Subscription 2: todos only (Scratch topic) — feeds task cache.
    let (_tasks_sub_id, mut tasks_rx) = client
        .subscribe(&SubscribeRequest {
            topic: SubscriptionTopic::Scratch,
            filter: EntryFilter {
                kind: Some(EntryKind::Todo),
                ..Default::default()
            },
        })
        .await
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    // Subscription 3: activity log (RecentActivity topic) — feeds activity panel.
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

    // Initial snapshot: last 100 activity rows (oldest first so newest ends at top after push).
    if let Ok(resp) = client
        .send::<ListActivityRequest, ListActivityResponse>(
            METHOD_LIST_ACTIVITY,
            &ListActivityRequest { limit: Some(100) },
        )
        .await
    {
        // list_activity returns newest-first; reverse so oldest appends first → newest at index 0.
        for row in resp.rows.into_iter().rev() {
            app.activity.push_notification(&row, false);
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
    let mut tick = tokio::time::interval(Duration::from_millis(33));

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
            Some(bytes) = events_rx.recv() => {
                if let Ok(notif) = serde_json::from_slice::<JsonRpcNotification<EntryChangeNotification>>(&bytes) {
                    app.scratch.on_change(notif.params.change, notif.params.entry.clone());
                }
                terminal.draw(|f| app.render(f)).map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;
            }
            Some(bytes) = tasks_rx.recv() => {
                if let Ok(notif) = serde_json::from_slice::<JsonRpcNotification<EntryChangeNotification>>(&bytes) {
                    app.tasks.on_change(notif.params.change, notif.params.entry);
                }
                terminal.draw(|f| app.render(f)).map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;
            }
            Some(bytes) = activity_rx.recv() => {
                if let Ok(notif) = serde_json::from_slice::<JsonRpcNotification<ActivityNotification>>(&bytes) {
                    if notif.method == METHOD_NOTIFY_ACTIVITY {
                        app.activity.push_notification(&notif.params, true);
                    }
                }
                terminal.draw(|f| app.render(f)).map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;
            }
            _ = tick.tick() => {
                if !app.daemon_ok {
                    app.throbber_state.calc_next();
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
    // Priority 1: tag-add input active.
    if app.tag_input.is_some() {
        handle_tag_input(app, key, client).await;
        return Ok(false);
    }
    // Priority 2: tag-remove selection active.
    if app.tag_remove_active {
        handle_tag_remove(app, key, client).await;
        return Ok(false);
    }
    // Priority 3: body edit buffer active.
    if app.edit_buffer.is_some() {
        handle_edit_buffer(app, key, client).await;
        return Ok(false);
    }
    // Priority 4: delete confirm prompt.
    if app.delete_confirm {
        handle_delete_confirm(app, key, client).await;
        return Ok(false);
    }
    // Priority 5: detail overlay active.
    if app.detail_entry.is_some() {
        handle_detail(app, key, client).await?;
        return Ok(false);
    }
    // Priority 6: mode dispatch.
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
        Mode::Search => handle_search(app, key),
        Mode::TagFilter => handle_tag_filter(app, key),
    }
}

async fn handle_normal(
    app: &mut App,
    key: crossterm::event::KeyEvent,
    client: &mut Client,
) -> crate::error::Result<bool> {
    // Global keys — work in all views/panels.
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
        KeyCode::Char('t') => {
            app.view = match app.view {
                AppView::Inspector => AppView::Tasks,
                AppView::Tasks => AppView::Inspector,
            };
            return Ok(false);
        }
        _ => {}
    }

    // Tasks full-screen view.
    if app.view == AppView::Tasks {
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                app.tasks.nav_next_all();
            }
            KeyCode::Char('k') | KeyCode::Up => {
                app.tasks.nav_prev_all();
            }
            KeyCode::Char('s') => {
                app.tasks.status_filter = app.tasks.status_filter.next();
            }
            KeyCode::Char('d') => run_lifecycle_tasks(app, client, "done").await,
            KeyCode::Char('c') => run_lifecycle_tasks(app, client, "cancel").await,
            KeyCode::Char('b') => run_lifecycle_tasks(app, client, "block").await,
            KeyCode::Enter => {
                if let Some(entry) = app.tasks.all_selected_entry() {
                    app.detail_entry = Some(entry.clone());
                    app.delete_confirm = false;
                    app.edit_buffer = None;
                    app.pending_effects.push(EffectId::OverlayOpen);
                }
            }
            _ => {}
        }
        return Ok(false);
    }

    // Inspector view — panel navigation via Ctrl+h/l/j/k.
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

    // Inspector view — per-panel dispatch.
    match app.panel_focus {
        PanelFocus::Left => {
            match key.code {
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
                KeyCode::Char('d') => {
                    if left_cursor_is_todo(app) {
                        run_lifecycle_left(app, client, "done").await;
                    }
                }
                KeyCode::Char('c') => {
                    if left_cursor_is_todo(app) {
                        run_lifecycle_left(app, client, "cancel").await;
                    }
                }
                KeyCode::Char('b') => {
                    if left_cursor_is_todo(app) {
                        run_lifecycle_left(app, client, "block").await;
                    }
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
            }
        }
        PanelFocus::Today => {
            match key.code {
                KeyCode::Char('j') | KeyCode::Down => {
                    app.tasks.nav_next_today();
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    app.tasks.nav_prev_today();
                }
                KeyCode::Char('d') => run_lifecycle_today(app, client, "done").await,
                KeyCode::Char('c') => run_lifecycle_today(app, client, "cancel").await,
                KeyCode::Char('b') => run_lifecycle_today(app, client, "block").await,
                KeyCode::Enter => {
                    if let Some(entry) = app.tasks.today_selected_entry() {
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
            }
        }
        PanelFocus::Activity => {
            match key.code {
                KeyCode::Char('j') | KeyCode::Down => app.activity.scroll_down(),
                KeyCode::Char('k') | KeyCode::Up => app.activity.scroll_up(),
                KeyCode::Esc => {
                    app.panel_focus = PanelFocus::Left;
                    trigger_focus_change(app);
                }
                _ => {}
            }
        }
    }

    Ok(false)
}

/// Trigger border-glow and title-pulse pending effects on panel focus change.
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
        .map(|e| e.kind == EntryKind::Todo)
        .unwrap_or(false)
}

fn handle_search(app: &mut App, key: crossterm::event::KeyEvent) -> crate::error::Result<bool> {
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
    Ok(false)
}

async fn handle_detail(
    app: &mut App,
    key: crossterm::event::KeyEvent,
    client: &mut Client,
) -> crate::error::Result<()> {
    let is_todo = app
        .detail_entry
        .as_ref()
        .map(|e| e.kind == braint_proto::EntryKind::Todo)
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
                app.edit_buffer = Some(entry.body.clone());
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
        _ => {}
    }
    Ok(())
}

async fn handle_delete_confirm(
    app: &mut App,
    key: crossterm::event::KeyEvent,
    client: &mut Client,
) {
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
                    Ok(_) => app.status = "deleted".to_string(),
                    Err(e) => app.status = format!("error: {e}"),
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

async fn handle_edit_buffer(app: &mut App, key: crossterm::event::KeyEvent, client: &mut Client) {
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
                        app.status = "updated".to_string();
                    }
                    Ok(_) => {}
                    Err(e) => {
                        app.status = format!("error: {e}");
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

fn normalize_tag_input(raw: &str) -> String {
    const KNOWN_TAG_PREFIXES: &[&str] = &[
        "status:", "priority:", "when:", "due:", "scope:", "repeat:", "type:", "kind:", "project:",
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

async fn handle_tag_input(app: &mut App, key: crossterm::event::KeyEvent, client: &mut Client) {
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
                            app.status = format!("tagged: {}", &eid.to_string()[..8]);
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
                            app.status = format!("error: {e}");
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

async fn handle_tag_remove(app: &mut App, key: crossterm::event::KeyEvent, client: &mut Client) {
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
                    let req = IngestRequest { text, source: Source::Cli };
                    match client
                        .send::<IngestRequest, braint_proto::IngestResponse>(METHOD_INGEST, &req)
                        .await
                    {
                        Ok(braint_proto::IngestResponse::Committed { entry_id, .. }) => {
                            app.status = format!("untagged: {}", &entry_id.to_string()[..8]);
                            if let Some(e) = &mut app.detail_entry {
                                let toggled_set: std::collections::HashSet<String> =
                                    toggled_tags.iter().cloned().collect();
                                if let Some(p) = &e.project {
                                    if toggled_set.contains(&format!("project:{}", p.0)) {
                                        e.project = None;
                                    }
                                }
                                e.tags.principal.retain(|t| {
                                    !toggled_set.contains(&format!("{}:{}", t.prefix(), t.value()))
                                });
                                e.tags.free.retain(|f| !toggled_set.contains(&format!("#{f}")));
                                app.tag_remove_items = App::build_tag_remove_items(e);
                            }
                        }
                        Ok(_) => {}
                        Err(e) => {
                            app.status = format!("error: {e}");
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

fn handle_tag_filter(app: &mut App, key: crossterm::event::KeyEvent) -> crate::error::Result<bool> {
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
    Ok(false)
}

fn next_kind(kind: braint_proto::EntryKind) -> braint_proto::EntryKind {
    match kind {
        braint_proto::EntryKind::Idea => braint_proto::EntryKind::Todo,
        braint_proto::EntryKind::Todo => braint_proto::EntryKind::Note,
        braint_proto::EntryKind::Note => braint_proto::EntryKind::Capture,
        braint_proto::EntryKind::Capture => braint_proto::EntryKind::Idea,
    }
}

fn kind_str(kind: braint_proto::EntryKind) -> &'static str {
    match kind {
        braint_proto::EntryKind::Idea => "idea",
        braint_proto::EntryKind::Todo => "todo",
        braint_proto::EntryKind::Note => "note",
        braint_proto::EntryKind::Capture => "capture",
    }
}

async fn cycle_kind_on_detail(app: &mut App, client: &mut Client) {
    let (id, current_kind) = match &app.detail_entry {
        Some(e) => (e.id, e.kind),
        None => return,
    };
    let new_kind = next_kind(current_kind);
    let text = format!("retype {} {}", id, kind_str(new_kind));
    let req = IngestRequest { text, source: Source::Cli };
    match client
        .send::<IngestRequest, braint_proto::IngestResponse>(METHOD_INGEST, &req)
        .await
    {
        Ok(braint_proto::IngestResponse::Committed { entry_id, .. }) => {
            app.status = format!("retyped: {}", &entry_id.to_string()[..8]);
            if let Some(e) = &mut app.detail_entry {
                e.kind = new_kind;
            }
        }
        Ok(_) => {}
        Err(e) => {
            app.status = format!("error: {e}");
        }
    }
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
                if run_command(app, client, &cmd).await {
                    return Ok(true);
                }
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

/// Lifecycle verb on the Tasks full-screen list selection.
async fn run_lifecycle_tasks(app: &mut App, client: &mut Client, verb: &str) {
    let entry_id = app.tasks.all_selected_entry().map(|e| e.id);
    let id = match entry_id {
        Some(id) if !id.0.is_nil() => id,
        _ => {
            app.status = "no task selected".to_string();
            return;
        }
    };
    send_lifecycle(app, client, verb, id).await;
}

/// Lifecycle verb on the Today panel selection (Inspector view).
async fn run_lifecycle_today(app: &mut App, client: &mut Client, verb: &str) {
    let entry_id = app.tasks.today_selected_entry().map(|e| e.id);
    let id = match entry_id {
        Some(id) if !id.0.is_nil() => id,
        _ => {
            app.status = "no task selected".to_string();
            return;
        }
    };
    send_lifecycle(app, client, verb, id).await;
}

/// Lifecycle verb on the Left panel selection (Inspector view, Todo entries only).
async fn run_lifecycle_left(app: &mut App, client: &mut Client, verb: &str) {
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
            app.status = "no entry selected".to_string();
            return;
        }
    };
    send_lifecycle(app, client, verb, id).await;
}

/// Lifecycle verb on the entry currently shown in the detail overlay.
async fn run_lifecycle_on_detail(app: &mut App, client: &mut Client, verb: &str) {
    let entry_id = app.detail_entry.as_ref().map(|e| e.id);
    let id = match entry_id {
        Some(id) if !id.0.is_nil() => id,
        _ => {
            app.status = "no entry in detail".to_string();
            return;
        }
    };
    send_lifecycle(app, client, verb, id).await;
}

async fn send_lifecycle(
    app: &mut App,
    client: &mut Client,
    verb: &str,
    id: braint_proto::EntryId,
) {
    let text = format!("{verb} {id}");
    let req = IngestRequest { text, source: Source::Cli };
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

async fn run_command(app: &mut App, client: &mut Client, cmd: &str) -> bool {
    if cmd == "q" || cmd == "quit" {
        return true;
    }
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
    false
}
