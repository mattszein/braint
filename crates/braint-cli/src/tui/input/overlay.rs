//! Overlay key handlers — Detail, QuickCapture, ScratchTriage, Link, Review, WeekAssign, Batch.

use super::normal::{build_link_candidates, fetch_review_entries};
use crate::tui::app::App;
use crate::tui::app::overlay::{CaptureField, DetailSubMode, Overlay, ReviewLens, TriageSubMode};
use crate::tui::overlays::link::LINK_TYPES;
use crate::tui::panels::week::current_week_dates;
use braint_api::BraintClient;
use braint_core::normalize_tag;
use braint_proto::{
    CreateEntryRequest, CreateLinkRequest, EntryKind, TagPatchRequest, TaskStatus,
    UpdateEntryRequest,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

pub async fn handle(app: &mut App, key: KeyEvent, client: &mut BraintClient) {
    let Some(mut overlay) = app.active_overlay.take() else {
        return;
    };

    let keep = match &mut overlay {
        Overlay::Help => !matches!(
            key.code,
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('?')
        ),
        Overlay::Detail(state) => handle_detail(app, state, key, client).await,
        Overlay::QuickCapture(state) => handle_capture(app, state, key, client).await,
        Overlay::ScratchTriage(state) => handle_triage(app, state, key, client).await,
        Overlay::Link(state) => handle_link(app, state, key, client).await,
        Overlay::Review(state) => handle_review(state, key, client).await,
        Overlay::WeekAssign(state) => handle_week_assign(app, state, key, client).await,
        Overlay::BatchTag(state) => handle_batch_tag(app, state, key, client).await,
        Overlay::BatchDelete(ids) => handle_batch_delete(app, ids, key, client).await,
        Overlay::DeleteDocumentConfirm { id, .. } => {
            handle_delete_doc_confirm(app, *id, key, client).await
        }
    };

    if keep && app.active_overlay.is_none() {
        app.active_overlay = Some(overlay);
    }
}

async fn handle_detail(
    app: &mut App,
    state: &mut crate::tui::app::overlay::DetailState,
    key: KeyEvent,
    client: &mut BraintClient,
) -> bool {
    let entry_id = state.entry.id;

    match &mut state.sub_mode {
        DetailSubMode::DeleteConfirm => match key.code {
            KeyCode::Char('y') | KeyCode::Enter => {
                match client.delete_entry(&entry_id.to_string()).await {
                    Ok(_) => {
                        app.remove_entry(entry_id);
                        app.set_status("deleted");
                    }
                    Err(e) => app.set_status(format!("error: {e}")),
                }
                return false;
            }
            KeyCode::Char('n') | KeyCode::Esc => {
                state.sub_mode = DetailSubMode::View;
            }
            _ => {}
        },
        DetailSubMode::EditTitle(buf) => match key.code {
            KeyCode::Esc => state.sub_mode = DetailSubMode::View,
            KeyCode::Enter => {
                let title = std::mem::take(buf);
                match client
                    .update_entry(
                        &entry_id.to_string(),
                        &UpdateEntryRequest {
                            title: Some(title),
                            ..Default::default()
                        },
                    )
                    .await
                {
                    Ok(updated) => {
                        state.entry = updated.clone();
                        app.upsert_entry(updated);
                        app.set_status("updated title");
                    }
                    Err(e) => app.set_status(format!("error: {e}")),
                }
                state.sub_mode = DetailSubMode::View;
            }
            KeyCode::Backspace => {
                buf.pop();
            }
            KeyCode::Char(c) => {
                buf.push(c);
            }
            _ => {}
        },
        DetailSubMode::EditBody(buf) => match key.code {
            KeyCode::Esc => state.sub_mode = DetailSubMode::View,
            KeyCode::Enter => {
                let body = std::mem::take(buf);
                match client
                    .update_entry(
                        &entry_id.to_string(),
                        &UpdateEntryRequest {
                            body: Some(body),
                            ..Default::default()
                        },
                    )
                    .await
                {
                    Ok(updated) => {
                        state.entry = updated.clone();
                        app.upsert_entry(updated);
                        app.set_status("updated body");
                    }
                    Err(e) => app.set_status(format!("error: {e}")),
                }
                state.sub_mode = DetailSubMode::View;
            }
            KeyCode::Backspace => {
                buf.pop();
            }
            KeyCode::Char(c) => {
                buf.push(c);
            }
            _ => {}
        },
        DetailSubMode::TagAdd(buf) => match key.code {
            KeyCode::Esc => state.sub_mode = DetailSubMode::View,
            KeyCode::Enter => {
                let raw = std::mem::take(buf);
                let (add, remove, status_opt) = parse_tag_patch_input(&raw);
                if let Some(st) = status_opt
                    && let Ok(updated) = client
                        .update_entry(
                            &entry_id.to_string(),
                            &UpdateEntryRequest {
                                status: Some(Some(st)),
                                ..Default::default()
                            },
                        )
                        .await
                {
                    state.entry = updated.clone();
                    app.upsert_entry(updated);
                }
                if !add.is_empty() || !remove.is_empty() {
                    match client
                        .patch_tags(&entry_id.to_string(), &TagPatchRequest { add, remove })
                        .await
                    {
                        Ok(updated) => {
                            state.entry = updated.clone();
                            app.upsert_entry(updated);
                            app.set_status(format!("tagged: {}", entry_id.short()));
                        }
                        Err(e) => app.set_status(format!("error: {e}")),
                    }
                }
                state.sub_mode = DetailSubMode::View;
            }
            KeyCode::Backspace => {
                buf.pop();
            }
            KeyCode::Char(c) => {
                buf.push(c);
            }
            _ => {}
        },
        DetailSubMode::TagRemove {
            items,
            cursor,
            toggled,
        } => {
            let len = items.len();
            match key.code {
                KeyCode::Esc => state.sub_mode = DetailSubMode::View,
                KeyCode::Char('j') | KeyCode::Down if len > 0 => {
                    *cursor = (*cursor + 1) % len;
                }
                KeyCode::Char('k') | KeyCode::Up if len > 0 => {
                    *cursor = if *cursor == 0 { len - 1 } else { *cursor - 1 };
                }
                KeyCode::Char(' ') if len > 0 => {
                    if !toggled.remove(cursor) {
                        toggled.insert(*cursor);
                    }
                }
                KeyCode::Enter => {
                    let remove: Vec<String> = toggled
                        .iter()
                        .filter_map(|&i| items.get(i).cloned())
                        .collect();
                    if !remove.is_empty() {
                        match client
                            .patch_tags(
                                &entry_id.to_string(),
                                &TagPatchRequest {
                                    add: Vec::new(),
                                    remove,
                                },
                            )
                            .await
                        {
                            Ok(updated) => {
                                state.entry = updated.clone();
                                app.upsert_entry(updated);
                                app.set_status(format!("untagged: {}", entry_id.short()));
                            }
                            Err(e) => app.set_status(format!("error: {e}")),
                        }
                    }
                    state.sub_mode = DetailSubMode::View;
                }
                _ => {}
            }
        }
        DetailSubMode::View => {
            let is_task = state.entry.kind == EntryKind::Task;
            match key.code {
                KeyCode::Esc => return false,
                KeyCode::Char('D') => state.sub_mode = DetailSubMode::DeleteConfirm,
                KeyCode::Char('e') => {
                    state.sub_mode = DetailSubMode::EditTitle(state.entry.title.clone());
                }
                KeyCode::Char('E') => {
                    state.sub_mode = DetailSubMode::EditBody(state.entry.body.clone());
                }
                KeyCode::Char('+') => {
                    state.sub_mode = DetailSubMode::TagAdd(String::new());
                }
                KeyCode::Char('-') => {
                    state.sub_mode = DetailSubMode::TagRemove {
                        items: state.entry.tags.clone(),
                        cursor: 0,
                        toggled: Default::default(),
                    };
                }
                KeyCode::Char('d') if is_task => {
                    patch_detail_status(app, state, client, TaskStatus::Done).await;
                }
                KeyCode::Char('x') | KeyCode::Char('c') if is_task => {
                    patch_detail_status(app, state, client, TaskStatus::Cancelled).await;
                }
                KeyCode::Char('b') if is_task => {
                    patch_detail_status(app, state, client, TaskStatus::Blocked).await;
                }
                KeyCode::Char('o') if is_task => {
                    patch_detail_status(app, state, client, TaskStatus::Doing).await;
                }
                KeyCode::Char('K') => {
                    let new_kind = match state.entry.kind {
                        EntryKind::Task => EntryKind::Note,
                        EntryKind::Note => EntryKind::Task,
                    };
                    let new_status = if new_kind == EntryKind::Task {
                        Some(Some(state.entry.status.unwrap_or(TaskStatus::Open)))
                    } else {
                        Some(None)
                    };
                    match client
                        .update_entry(
                            &entry_id.to_string(),
                            &UpdateEntryRequest {
                                kind: Some(new_kind),
                                status: new_status,
                                ..Default::default()
                            },
                        )
                        .await
                    {
                        Ok(updated) => {
                            state.entry = updated.clone();
                            app.upsert_entry(updated);
                            app.set_status(format!("retyped -> {}", new_kind.as_str()));
                        }
                        Err(e) => app.set_status(format!("error: {e}")),
                    }
                }
                KeyCode::Char('L') => {
                    let from_id = braint_proto::EntityId::from(entry_id);
                    let targets = build_link_candidates(app, from_id, "");
                    app.active_overlay = Some(Overlay::Link(crate::tui::app::overlay::LinkState {
                        from_id,
                        from_title: state.entry.title.clone(),
                        query: String::new(),
                        target_cursor: 0,
                        type_cursor: 0,
                        targets,
                    }));
                    return false;
                }
                _ => {}
            }
        }
    }
    true
}

async fn patch_detail_status(
    app: &mut App,
    state: &mut crate::tui::app::overlay::DetailState,
    client: &BraintClient,
    status: TaskStatus,
) {
    match client
        .update_entry(
            &state.entry.id.to_string(),
            &UpdateEntryRequest {
                status: Some(Some(status)),
                ..Default::default()
            },
        )
        .await
    {
        Ok(updated) => {
            state.entry = updated.clone();
            app.upsert_entry(updated);
            app.set_status(format!("status: {}", status.as_str()));
        }
        Err(e) => app.set_status(format!("error: {e}")),
    }
}

async fn handle_capture(
    app: &mut App,
    state: &mut crate::tui::app::overlay::CaptureState,
    key: KeyEvent,
    client: &mut BraintClient,
) -> bool {
    if key.modifiers.contains(KeyModifiers::ALT) {
        match key.code {
            KeyCode::Char('1') => {
                state.kind = EntryKind::Task;
                return true;
            }
            KeyCode::Char('2') => {
                state.kind = EntryKind::Note;
                return true;
            }
            _ => {}
        }
    }

    match key.code {
        KeyCode::Esc => return false,
        KeyCode::Tab | KeyCode::Down => {
            state.active_field = state.active_field.next();
            return true;
        }
        KeyCode::BackTab | KeyCode::Up => {
            state.active_field = state.active_field.prev();
            return true;
        }
        KeyCode::Left | KeyCode::Right if state.active_field == CaptureField::Kind => {
            state.kind = match state.kind {
                EntryKind::Task => EntryKind::Note,
                EntryKind::Note => EntryKind::Task,
            };
            return true;
        }
        KeyCode::Enter => {
            let title = state.title.trim().to_string();
            if title.is_empty() {
                app.set_status("title is required");
                state.active_field = CaptureField::Title;
                return true;
            }
            let mut tags = Vec::new();
            let scope = state.scope.trim();
            if !scope.is_empty()
                && !scope.eq_ignore_ascii_case("always")
                && let Some(norm) = normalize_tag(&format!("scope:{scope}"))
            {
                tags.push(norm);
            }
            let proj = state.project.trim();
            if !proj.is_empty()
                && let Some(norm) = normalize_tag(&format!("project:{proj}"))
                && !tags.contains(&norm)
            {
                tags.push(norm);
            }
            for cat_tok in state.categories.split([',', ' ']) {
                let c = cat_tok.trim();
                if !c.is_empty()
                    && let Some(norm) = normalize_tag(&format!("category:{c}"))
                    && !tags.contains(&norm)
                {
                    tags.push(norm);
                }
            }
            let when = state.when.trim();
            if !when.is_empty()
                && let Some(norm) = normalize_tag(&format!("when:{when}"))
                && !tags.contains(&norm)
            {
                tags.push(norm);
            }
            for tok in state.tags.split_whitespace() {
                let stripped = tok.trim_start_matches('+');
                if let Some(norm) = normalize_tag(stripped)
                    && !tags.contains(&norm)
                {
                    tags.push(norm);
                }
            }

            let req = CreateEntryRequest {
                kind: state.kind,
                title,
                body: state.body.trim().to_string(),
                status: (state.kind == EntryKind::Task).then_some(TaskStatus::Open),
                tags,
            };
            match client.create_entry(&req).await {
                Ok(created) => {
                    app.daemon_ok = true;
                    app.set_status(format!(
                        "captured {}: {}",
                        created.kind.as_str(),
                        created.id.short()
                    ));
                    app.upsert_entry(created);
                }
                Err(e) => {
                    app.daemon_ok = false;
                    app.set_status(format!("error: {e}"));
                }
            }
            return false;
        }
        KeyCode::Backspace => match state.active_field {
            CaptureField::Title => {
                state.title.pop();
            }
            CaptureField::Scope => {
                state.scope.pop();
            }
            CaptureField::Project => {
                state.project.pop();
            }
            CaptureField::Categories => {
                state.categories.pop();
            }
            CaptureField::When => {
                state.when.pop();
            }
            CaptureField::Tags => {
                state.tags.pop();
            }
            CaptureField::Body => {
                state.body.pop();
            }
            CaptureField::Kind => {}
        },
        KeyCode::Char(c) => match state.active_field {
            CaptureField::Title => state.title.push(c),
            CaptureField::Scope => state.scope.push(c),
            CaptureField::Project => state.project.push(c),
            CaptureField::Categories => state.categories.push(c),
            CaptureField::When => state.when.push(c),
            CaptureField::Tags => state.tags.push(c),
            CaptureField::Body => state.body.push(c),
            CaptureField::Kind => {
                if c == '1' {
                    state.kind = EntryKind::Task;
                } else if c == '2' {
                    state.kind = EntryKind::Note;
                }
            }
        },
        _ => {}
    }
    true
}

async fn handle_triage(
    app: &mut App,
    state: &mut crate::tui::app::overlay::TriageState,
    key: KeyEvent,
    client: &mut BraintClient,
) -> bool {
    let Some(entry_id) = state.current_id() else {
        return !matches!(key.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q'));
    };

    match &mut state.mode {
        TriageSubMode::ConfirmDrop => match key.code {
            KeyCode::Char('y') | KeyCode::Enter => {
                match client.delete_entry(&entry_id.to_string()).await {
                    Ok(_) => {
                        app.remove_entry(entry_id);
                        app.set_status("dropped scratch item");
                        state.mode = TriageSubMode::Overview;
                        state.index += 1;
                    }
                    Err(e) => app.set_status(format!("error: {e}")),
                }
            }
            KeyCode::Char('n') | KeyCode::Esc => {
                state.mode = TriageSubMode::Overview;
            }
            _ => {}
        },
        TriageSubMode::AddTags(buf) => match key.code {
            KeyCode::Esc => state.mode = TriageSubMode::Overview,
            KeyCode::Enter => {
                let raw = std::mem::take(buf);
                let (add, remove, _) = parse_tag_patch_input(&raw);
                if !add.is_empty() || !remove.is_empty() {
                    match client
                        .patch_tags(&entry_id.to_string(), &TagPatchRequest { add, remove })
                        .await
                    {
                        Ok(updated) => {
                            app.upsert_entry(updated);
                            app.set_status("tags updated");
                        }
                        Err(e) => app.set_status(format!("error: {e}")),
                    }
                }
                state.mode = TriageSubMode::Overview;
            }
            KeyCode::Backspace => {
                buf.pop();
            }
            KeyCode::Char(c) => {
                buf.push(c);
            }
            _ => {}
        },
        TriageSubMode::AddCategories(buf) => match key.code {
            KeyCode::Esc => state.mode = TriageSubMode::Overview,
            KeyCode::Enter => {
                let raw = std::mem::take(buf);
                let mut add = Vec::new();
                for tok in raw.split([',', ' ']) {
                    let c = tok.trim();
                    if !c.is_empty()
                        && let Some(norm) = normalize_tag(&format!("category:{c}"))
                    {
                        add.push(norm);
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
                        Ok(updated) => {
                            app.upsert_entry(updated);
                            app.set_status("categories updated");
                        }
                        Err(e) => app.set_status(format!("error: {e}")),
                    }
                }
                state.mode = TriageSubMode::Overview;
            }
            KeyCode::Backspace => {
                buf.pop();
            }
            KeyCode::Char(c) => {
                buf.push(c);
            }
            _ => {}
        },
        TriageSubMode::PickScope { input, cursor } => {
            let existing = app.existing_scope_names();
            let q = input.trim().to_ascii_lowercase();
            let filtered: Vec<String> = existing
                .into_iter()
                .filter(|s| q.is_empty() || s.to_ascii_lowercase().contains(&q))
                .collect();

            match key.code {
                KeyCode::Esc => state.mode = TriageSubMode::Overview,
                KeyCode::Down => {
                    if !filtered.is_empty() {
                        *cursor = (*cursor + 1) % filtered.len().min(6);
                    }
                }
                KeyCode::Up => {
                    let count = filtered.len().min(6);
                    if count > 0 {
                        *cursor = if *cursor == 0 { count - 1 } else { *cursor - 1 };
                    }
                }
                KeyCode::Enter => {
                    let chosen = if !q.is_empty() && filtered.is_empty() {
                        Some(q)
                    } else if !q.is_empty() {
                        filtered.get(*cursor).cloned().or(Some(q))
                    } else {
                        filtered.get(*cursor).cloned()
                    };
                    if let Some(sc) = chosen
                        && !sc.eq_ignore_ascii_case("always")
                        && let Some(norm) = normalize_tag(&format!("scope:{sc}"))
                    {
                        let remove: Vec<String> = app
                            .entries
                            .iter()
                            .find(|e| e.id == entry_id)
                            .map(|e| {
                                e.tags
                                    .iter()
                                    .filter(|t| t.starts_with("scope:") && *t != "scope:always")
                                    .cloned()
                                    .collect()
                            })
                            .unwrap_or_default();
                        match client
                            .patch_tags(
                                &entry_id.to_string(),
                                &TagPatchRequest {
                                    add: vec![norm],
                                    remove,
                                },
                            )
                            .await
                        {
                            Ok(updated) => {
                                app.upsert_entry(updated);
                                app.set_status(format!("set scope:{sc}"));
                            }
                            Err(e) => app.set_status(format!("error: {e}")),
                        }
                    }
                    state.mode = TriageSubMode::Overview;
                }
                KeyCode::Backspace => {
                    input.pop();
                    *cursor = 0;
                }
                KeyCode::Char(c) => {
                    input.push(c);
                    *cursor = 0;
                }
                _ => {}
            }
        }
        TriageSubMode::PickProject { input, cursor } => {
            let existing = app.existing_project_names();
            let q = input.trim().to_ascii_lowercase();
            let filtered: Vec<String> = existing
                .into_iter()
                .filter(|p| q.is_empty() || p.to_ascii_lowercase().contains(&q))
                .collect();

            match key.code {
                KeyCode::Esc => state.mode = TriageSubMode::Overview,
                KeyCode::Down => {
                    if !filtered.is_empty() {
                        *cursor = (*cursor + 1) % filtered.len().min(6);
                    }
                }
                KeyCode::Up => {
                    let count = filtered.len().min(6);
                    if count > 0 {
                        *cursor = if *cursor == 0 { count - 1 } else { *cursor - 1 };
                    }
                }
                KeyCode::Enter => {
                    let chosen = if !q.is_empty() && filtered.is_empty() {
                        Some(q)
                    } else if !q.is_empty() {
                        filtered.get(*cursor).cloned().or(Some(q))
                    } else {
                        filtered.get(*cursor).cloned()
                    };
                    if let Some(proj) = chosen
                        && let Some(norm) = normalize_tag(&format!("project:{proj}"))
                    {
                        let remove: Vec<String> = app
                            .entries
                            .iter()
                            .find(|e| e.id == entry_id)
                            .map(|e| {
                                e.tags
                                    .iter()
                                    .filter(|t| t.starts_with("project:") && **t != norm)
                                    .cloned()
                                    .collect()
                            })
                            .unwrap_or_default();
                        match client
                            .patch_tags(
                                &entry_id.to_string(),
                                &TagPatchRequest {
                                    add: vec![norm],
                                    remove,
                                },
                            )
                            .await
                        {
                            Ok(updated) => {
                                app.upsert_entry(updated);
                                app.set_status(format!("assigned project:{proj}"));
                                state.mode = TriageSubMode::Overview;
                                state.index += 1;
                            }
                            Err(e) => app.set_status(format!("error: {e}")),
                        }
                    } else {
                        state.mode = TriageSubMode::Overview;
                    }
                }
                KeyCode::Backspace => {
                    input.pop();
                    *cursor = 0;
                }
                KeyCode::Char(c) => {
                    input.push(c);
                    *cursor = 0;
                }
                _ => {}
            }
        }
        TriageSubMode::Overview => match key.code {
            KeyCode::Esc => return false,
            KeyCode::Char('n') | KeyCode::Right | KeyCode::Enter => {
                state.index += 1;
            }
            KeyCode::Char('s') => {
                state.mode = TriageSubMode::PickScope {
                    input: String::new(),
                    cursor: 0,
                };
            }
            KeyCode::Char('p') => {
                state.mode = TriageSubMode::PickProject {
                    input: String::new(),
                    cursor: 0,
                };
            }
            KeyCode::Char('c') => {
                state.mode = TriageSubMode::AddCategories(String::new());
            }
            KeyCode::Char('+') => {
                state.mode = TriageSubMode::AddTags(String::new());
            }
            KeyCode::Char('D') => {
                state.mode = TriageSubMode::ConfirmDrop;
            }
            KeyCode::Char('1') => {
                triage_set_kind(
                    app,
                    client,
                    entry_id,
                    EntryKind::Task,
                    Some(TaskStatus::Open),
                )
                .await;
            }
            KeyCode::Char('2') => {
                triage_set_kind(app, client, entry_id, EntryKind::Note, None).await;
            }
            KeyCode::Char('t') => {
                if let Ok(updated) = client
                    .patch_tags(
                        &entry_id.to_string(),
                        &TagPatchRequest {
                            add: vec!["when:today".to_string()],
                            remove: Vec::new(),
                        },
                    )
                    .await
                {
                    app.upsert_entry(updated);
                    app.set_status("tagged when:today");
                }
            }
            KeyCode::Char('a') => {
                let is_pinned = app
                    .entries
                    .iter()
                    .find(|e| e.id == entry_id)
                    .is_some_and(|e| e.is_pinned_always());
                let patch = if is_pinned {
                    TagPatchRequest {
                        add: Vec::new(),
                        remove: vec!["pin:always".to_string(), "scope:always".to_string()],
                    }
                } else {
                    TagPatchRequest {
                        add: vec!["pin:always".to_string()],
                        remove: vec!["scope:always".to_string()],
                    }
                };
                if let Ok(updated) = client.patch_tags(&entry_id.to_string(), &patch).await {
                    app.upsert_entry(updated);
                    app.set_status(if is_pinned {
                        "removed pin:always"
                    } else {
                        "pinned pin:always"
                    });
                }
            }
            _ => {}
        },
    }

    true
}

async fn triage_set_kind(
    app: &mut App,
    client: &BraintClient,
    id: braint_proto::EntryId,
    kind: EntryKind,
    status: Option<TaskStatus>,
) {
    match client
        .update_entry(
            &id.to_string(),
            &UpdateEntryRequest {
                kind: Some(kind),
                status: Some(status),
                ..Default::default()
            },
        )
        .await
    {
        Ok(updated) => {
            app.upsert_entry(updated);
            app.set_status(format!("promoted -> {}", kind.as_str()));
        }
        Err(e) => app.set_status(format!("error: {e}")),
    }
}

async fn handle_link(
    app: &mut App,
    state: &mut crate::tui::app::overlay::LinkState,
    key: KeyEvent,
    client: &mut BraintClient,
) -> bool {
    match key.code {
        KeyCode::Esc => return false,
        KeyCode::Enter => {
            if let Some(target) = state.targets.get(state.target_cursor) {
                let direction = LINK_TYPES
                    .get(state.type_cursor)
                    .copied()
                    .unwrap_or(braint_proto::LinkDirection::RelatesTo);
                match client
                    .add_link(&CreateLinkRequest {
                        from: state.from_id,
                        to: target.id,
                        direction,
                    })
                    .await
                {
                    Ok(_) => {
                        app.preview.invalidate();
                        app.set_status(format!("linked -> {}", target.id.short()));
                    }
                    Err(e) => app.set_status(format!("error: {e}")),
                }
            }
            return false;
        }
        KeyCode::Down | KeyCode::Char('j') if !state.targets.is_empty() => {
            state.target_cursor = (state.target_cursor + 1) % state.targets.len();
        }
        KeyCode::Up | KeyCode::Char('k') if !state.targets.is_empty() => {
            state.target_cursor = if state.target_cursor == 0 {
                state.targets.len() - 1
            } else {
                state.target_cursor - 1
            };
        }
        KeyCode::Right | KeyCode::Char('l') => {
            state.type_cursor = (state.type_cursor + 1) % LINK_TYPES.len();
        }
        KeyCode::Left | KeyCode::Char('h') => {
            state.type_cursor = if state.type_cursor == 0 {
                LINK_TYPES.len() - 1
            } else {
                state.type_cursor - 1
            };
        }
        KeyCode::Backspace => {
            state.query.pop();
            state.targets = build_link_candidates(app, state.from_id, &state.query);
            state.target_cursor = 0;
        }
        KeyCode::Char(c) => {
            state.query.push(c);
            state.targets = build_link_candidates(app, state.from_id, &state.query);
            state.target_cursor = 0;
        }
        _ => {}
    }
    true
}

async fn handle_review(
    state: &mut crate::tui::app::overlay::ReviewState,
    key: KeyEvent,
    client: &mut BraintClient,
) -> bool {
    let next_lens = match key.code {
        KeyCode::Esc => return false,
        KeyCode::Char('D') => Some(ReviewLens::Day),
        KeyCode::Char('W') => Some(ReviewLens::Week),
        KeyCode::Char('M') => Some(ReviewLens::Month),
        KeyCode::Char('Q') => Some(ReviewLens::Quarter),
        KeyCode::Char('Y') => Some(ReviewLens::Year),
        _ => None,
    };
    if let Some(lens) = next_lens {
        state.lens = lens;
        state.entries = fetch_review_entries(client, lens).await;
    }
    true
}

async fn handle_week_assign(
    app: &mut App,
    state: &mut crate::tui::app::overlay::AssignState,
    key: KeyEvent,
    client: &mut BraintClient,
) -> bool {
    match key.code {
        KeyCode::Esc => return false,
        KeyCode::Char('h') | KeyCode::Left if state.day_cursor > 0 => {
            state.day_cursor -= 1;
        }
        KeyCode::Char('l') | KeyCode::Right if state.day_cursor < 6 => {
            state.day_cursor += 1;
        }
        KeyCode::Enter => {
            let dates = current_week_dates(app.week_offset);
            if let Some(date) = dates.get(state.day_cursor) {
                let remove_old: Vec<String> = app
                    .entries
                    .iter()
                    .find(|e| e.id == state.entry_id)
                    .map(|e| {
                        e.tags
                            .iter()
                            .filter(|t| t.starts_with("when:"))
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                match client
                    .patch_tags(
                        &state.entry_id.to_string(),
                        &TagPatchRequest {
                            add: vec![format!("when:{date}")],
                            remove: remove_old,
                        },
                    )
                    .await
                {
                    Ok(updated) => {
                        app.set_status(format!("scheduled {date}"));
                        app.upsert_entry(updated);
                    }
                    Err(e) => app.set_status(format!("error: {e}")),
                }
            }
            return false;
        }
        _ => {}
    }
    true
}

async fn handle_batch_tag(
    app: &mut App,
    state: &mut crate::tui::app::overlay::BatchTagState,
    key: KeyEvent,
    client: &mut BraintClient,
) -> bool {
    match key.code {
        KeyCode::Esc => return false,
        KeyCode::Enter => {
            let (add, remove, status_opt) = parse_tag_patch_input(&state.input);
            let mut count = 0usize;
            for id in &state.entry_ids {
                if let Some(st) = status_opt
                    && let Ok(updated) = client
                        .update_entry(
                            &id.to_string(),
                            &UpdateEntryRequest {
                                status: Some(Some(st)),
                                ..Default::default()
                            },
                        )
                        .await
                {
                    app.upsert_entry(updated);
                }
                if !add.is_empty() || !remove.is_empty() {
                    match client
                        .patch_tags(
                            &id.to_string(),
                            &TagPatchRequest {
                                add: add.clone(),
                                remove: remove.clone(),
                            },
                        )
                        .await
                    {
                        Ok(updated) => {
                            app.upsert_entry(updated);
                            count += 1;
                        }
                        Err(e) => {
                            app.set_status(format!("error: {e}"));
                            return false;
                        }
                    }
                }
            }
            if state.entry_ids.len() > 1 {
                app.selected_ids.clear();
            }
            if count > 0 {
                app.set_status(format!("tagged {count} entry(ies)"));
            }
            return false;
        }
        KeyCode::Backspace => {
            state.input.pop();
        }
        KeyCode::Char(c) => {
            state.input.push(c);
        }
        _ => {}
    }
    true
}

async fn handle_batch_delete(
    app: &mut App,
    ids: &[braint_proto::EntryId],
    key: KeyEvent,
    client: &mut BraintClient,
) -> bool {
    match key.code {
        KeyCode::Char('y') | KeyCode::Enter => {
            let mut count = 0usize;
            for &id in ids {
                match client.delete_entry(&id.to_string()).await {
                    Ok(_) => {
                        app.remove_entry(id);
                        count += 1;
                    }
                    Err(e) => {
                        app.set_status(format!("error: {e}"));
                        return false;
                    }
                }
            }
            app.selected_ids.clear();
            app.set_status(format!("deleted {count} entry(ies)"));
            false
        }
        KeyCode::Char('n') | KeyCode::Esc => false,
        _ => true,
    }
}

async fn handle_delete_doc_confirm(
    app: &mut App,
    id: braint_proto::DocumentRefId,
    key: KeyEvent,
    client: &mut BraintClient,
) -> bool {
    match key.code {
        KeyCode::Char('y') | KeyCode::Enter => {
            match client.delete_document(&id.to_string()).await {
                Ok(_) => {
                    app.remove_document(id);
                    app.set_status(format!("removed doc {}", id.short()));
                }
                Err(e) => app.set_status(format!("error: {e}")),
            }
            false
        }
        KeyCode::Char('n') | KeyCode::Esc => false,
        _ => true,
    }
}

/// Parse `+tag`, `-tag`, `status:<state>`, `project:<name>`, or bare `#tag` / `tag` tokens.
pub fn parse_tag_patch_input(raw: &str) -> (Vec<String>, Vec<String>, Option<TaskStatus>) {
    let mut add = Vec::new();
    let mut remove = Vec::new();
    let mut status_update = None;

    for tok in raw.split_whitespace() {
        if let Some(rem) = tok.strip_prefix('-') {
            if let Some(norm) = normalize_tag(rem) {
                remove.push(norm);
            }
            continue;
        }
        let clean = tok.strip_prefix('+').unwrap_or(tok);
        if let Some(st) = clean.to_ascii_lowercase().strip_prefix("status:")
            && let Ok(parsed) = st.parse::<TaskStatus>()
        {
            status_update = Some(parsed);
            continue;
        }
        if let Some(norm) = normalize_tag(clean) {
            add.push(norm);
        }
    }
    (add, remove, status_update)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_add_remove_and_status_tags() {
        let (add, rem, st) =
            parse_tag_patch_input("+urgent project:Braint -someday status:doing #rust");
        assert_eq!(add, vec!["#urgent", "project:braint", "#rust"]);
        assert_eq!(rem, vec!["#someday"]);
        assert_eq!(st, Some(TaskStatus::Doing));
    }
}
