//! Human shorthand verb handler (`POST /api/v1/ingest`).

use crate::server::{error::ApiError, state::DaemonState};
use braint_core::{BuiltinVerb, normalize_tag, parse_shorthand, parse_verb};
use braint_proto::{
    CreateEntryRequest, EntityId, Entry, EntryKind, EntryLink, Hlc, IngestOutcome,
    IngestTextRequest, LinkDirection, PluginVerbRequest, PluginVerbResponse, TagPatchRequest,
    TaskStatus, UpdateEntryRequest, WsEvent,
};

/// Parse `req.text` with the v0.2 verb parser, route plugin verbs or built-in verbs,
/// persist via `braint-storage`, and publish [`WsEvent`] deltas.
pub async fn handle(
    state: &DaemonState,
    actor: &str,
    req: IngestTextRequest,
) -> Result<IngestOutcome, ApiError> {
    let parsed = parse_verb(&req.text)?;

    // Route extension verbs claimed by loaded subprocess plugins first.
    if state.plugins.owns_verb(&parsed.verb) {
        let plugin_body = if !parsed.title.is_empty() {
            parsed.title.clone()
        } else {
            parsed.positional.join(" ")
        };

        let current_entry = if state.plugins.verb_takes_entry_id(&parsed.verb) {
            let first = plugin_body
                .split_whitespace()
                .next()
                .ok_or_else(|| ApiError::bad_request("plugin verb requires an entry ID"))?;
            let entry_id = state.resolve_entry_id(first)?;
            let entry = state
                .storage
                .get_entry(entry_id)?
                .ok_or_else(|| ApiError::not_found(format!("entry '{first}' not found")))?;
            Some(entry)
        } else {
            None
        };

        let plugin_req = PluginVerbRequest {
            verb: parsed.verb.clone(),
            body: plugin_body,
            tags: parsed.add_tags.clone(),
            current_entry,
        };
        let plugin_resp = state
            .plugins
            .route_verb(&parsed.verb, plugin_req)
            .await
            .map_err(|e| ApiError::internal(format!("plugin error: {e}")))?;

        let plugin_actor = format!("plugin:{}", parsed.verb);
        return handle_plugin_response(state, &plugin_actor, plugin_resp).await;
    }

    // Fall back to shorthand `idea` capture if first token isn't a built-in verb.
    let inv = if parsed.builtin.is_some() {
        parsed
    } else {
        parse_shorthand(&req.text)?
    };

    let Some(builtin) = inv.builtin else {
        return Err(ApiError::bad_request(format!(
            "unknown verb '{}'",
            inv.verb
        )));
    };

    match builtin {
        BuiltinVerb::Idea | BuiltinVerb::Task | BuiltinVerb::Note => {
            if inv.title.trim().is_empty() {
                return Err(ApiError::bad_request("entry title must not be empty"));
            }
            let kind = builtin.entry_kind().unwrap_or(EntryKind::Note);
            let mut tags = inv.add_tags;
            if builtin != BuiltinVerb::Idea
                && inv.projects.is_empty()
                && let Some(ref focus) = req.focus_project
                && let Some(proj_tag) = normalize_tag(&format!("project:{focus}"))
                && !tags.contains(&proj_tag)
            {
                tags.push(proj_tag);
            }
            let status = if kind == EntryKind::Task {
                Some(inv.status.unwrap_or(TaskStatus::Open))
            } else {
                None
            };
            let entry = state
                .storage
                .create_entry(
                    actor,
                    CreateEntryRequest {
                        kind,
                        title: inv.title,
                        body: inv.body,
                        status,
                        tags,
                    },
                )
                .await?;
            state.publish(WsEvent::EntryCreated {
                entry: entry.clone(),
            });
            state.publish_latest_activity();
            Ok(IngestOutcome::Entry { entry })
        }
        BuiltinVerb::Done | BuiltinVerb::Cancel => {
            let id_tok = inv.positional.first().ok_or_else(|| {
                ApiError::bad_request(format!("'{}' requires an entry ID", inv.verb))
            })?;
            let id = state.resolve_entry_id(id_tok)?;
            let target_status = if builtin == BuiltinVerb::Done {
                TaskStatus::Done
            } else {
                TaskStatus::Cancelled
            };
            let entry = state
                .storage
                .update_entry(
                    actor,
                    id,
                    UpdateEntryRequest {
                        status: Some(Some(target_status)),
                        ..Default::default()
                    },
                )
                .await?;
            state.publish(WsEvent::EntryUpdated {
                entry: entry.clone(),
            });
            state.publish_latest_activity();
            Ok(IngestOutcome::Entry { entry })
        }
        BuiltinVerb::Status => {
            let id_tok = inv
                .positional
                .first()
                .ok_or_else(|| ApiError::bad_request("'status' requires <id> <state>"))?;
            let id = state.resolve_entry_id(id_tok)?;
            let status = if let Some(s) = inv.status {
                s
            } else if let Some(tok) = inv.positional.get(1) {
                tok.parse::<TaskStatus>()
                    .map_err(|e| ApiError::bad_request(e.to_string()))?
            } else {
                return Err(ApiError::bad_request(
                    "'status' requires target state (open|doing|blocked|done|cancelled)",
                ));
            };
            let entry = state
                .storage
                .update_entry(
                    actor,
                    id,
                    UpdateEntryRequest {
                        status: Some(Some(status)),
                        ..Default::default()
                    },
                )
                .await?;
            state.publish(WsEvent::EntryUpdated {
                entry: entry.clone(),
            });
            state.publish_latest_activity();
            Ok(IngestOutcome::Entry { entry })
        }
        BuiltinVerb::Edit => {
            let id_tok = inv
                .positional
                .first()
                .ok_or_else(|| ApiError::bad_request("'edit' requires an entry ID"))?;
            let id = state.resolve_entry_id(id_tok)?;

            let has_field_update =
                !inv.title.is_empty() || !inv.body.is_empty() || inv.status.is_some();
            let has_tag_update = !inv.add_tags.is_empty() || !inv.remove_tags.is_empty();
            if !has_field_update && !has_tag_update {
                return Err(ApiError::bad_request(
                    "'edit' requires -- <text>, status:<state>, or +/-tags",
                ));
            }

            let mut entry: Option<Entry> = None;
            if has_field_update {
                entry = Some(
                    state
                        .storage
                        .update_entry(
                            actor,
                            id,
                            UpdateEntryRequest {
                                kind: None,
                                title: (!inv.title.is_empty()).then_some(inv.title),
                                body: (!inv.body.is_empty()).then_some(inv.body),
                                status: inv.status.map(Some),
                            },
                        )
                        .await?,
                );
            }
            if has_tag_update {
                entry = Some(
                    state
                        .storage
                        .patch_tags(
                            actor,
                            id,
                            TagPatchRequest {
                                add: inv.add_tags,
                                remove: inv.remove_tags,
                            },
                        )
                        .await?,
                );
            }
            let entry = entry.ok_or_else(|| ApiError::internal("missing edit result"))?;
            state.publish(WsEvent::EntryUpdated {
                entry: entry.clone(),
            });
            state.publish_latest_activity();
            Ok(IngestOutcome::Entry { entry })
        }
        BuiltinVerb::Tag => {
            let id_tok = inv
                .positional
                .first()
                .ok_or_else(|| ApiError::bad_request("'tag' requires an entry ID"))?;
            let id = state.resolve_entry_id(id_tok)?;

            let has_tag_update = !inv.add_tags.is_empty() || !inv.remove_tags.is_empty();
            if inv.status.is_none() && !has_tag_update {
                return Err(ApiError::bad_request("'tag' requires at least one tag"));
            }

            let mut entry: Option<Entry> = None;
            if let Some(status) = inv.status {
                entry = Some(
                    state
                        .storage
                        .update_entry(
                            actor,
                            id,
                            UpdateEntryRequest {
                                status: Some(Some(status)),
                                ..Default::default()
                            },
                        )
                        .await?,
                );
            }
            if has_tag_update {
                entry = Some(
                    state
                        .storage
                        .patch_tags(
                            actor,
                            id,
                            TagPatchRequest {
                                add: inv.add_tags,
                                remove: inv.remove_tags,
                            },
                        )
                        .await?,
                );
            }
            let entry = entry.ok_or_else(|| ApiError::internal("missing tag result"))?;
            state.publish(WsEvent::EntryUpdated {
                entry: entry.clone(),
            });
            state.publish_latest_activity();
            Ok(IngestOutcome::Entry { entry })
        }
        BuiltinVerb::Rm => {
            let id_tok = inv
                .positional
                .first()
                .ok_or_else(|| ApiError::bad_request("'rm' requires an entry ID"))?;
            let id = state.resolve_entry_id(id_tok)?;
            let deleted_at = state.storage.delete_entry(actor, id).await?;
            state.publish(WsEvent::EntryDeleted { id, deleted_at });
            state.publish_latest_activity();
            Ok(IngestOutcome::Deleted { id, deleted_at })
        }
        BuiltinVerb::Link | BuiltinVerb::Unlink => {
            if inv.positional.len() < 2 {
                return Err(ApiError::bad_request(format!(
                    "'{}' requires <from_id> <to_id> [direction]",
                    inv.verb
                )));
            }
            let from_id = state.resolve_entry_id(&inv.positional[0])?;
            let to_id = state.resolve_entry_id(&inv.positional[1])?;
            let direction = match inv.positional.get(2) {
                Some(raw) => raw
                    .parse::<LinkDirection>()
                    .map_err(|e| ApiError::bad_request(e.to_string()))?,
                None => LinkDirection::RelatesTo,
            };
            let from = EntityId::from(from_id);
            let to = EntityId::from(to_id);
            if builtin == BuiltinVerb::Link {
                let link = state.storage.add_link(actor, from, to, direction).await?;
                state.publish(WsEvent::LinkAdded { link: link.clone() });
                state.publish_latest_activity();
                Ok(IngestOutcome::Linked { link })
            } else {
                let removed = state
                    .storage
                    .remove_link(actor, from, to, direction)
                    .await?;
                if removed {
                    let (link_type, swap) = direction.to_canonical();
                    let (canon_from, canon_to) = if swap { (to, from) } else { (from, to) };
                    state.publish(WsEvent::LinkRemoved {
                        link: EntryLink {
                            from: canon_from,
                            to: canon_to,
                            link_type,
                            added_hlc: Hlc::default(),
                            removed_hlc: None,
                        },
                    });
                    state.publish_latest_activity();
                }
                Ok(IngestOutcome::Unlinked { from, to, removed })
            }
        }
        BuiltinVerb::Focus => Err(ApiError::bad_request(
            "focus is managed client-side (`braint focus <project>`)",
        )),
    }
}

async fn handle_plugin_response(
    state: &DaemonState,
    actor: &str,
    resp: PluginVerbResponse,
) -> Result<IngestOutcome, ApiError> {
    match resp {
        PluginVerbResponse::Create { entry } => {
            let created = state
                .storage
                .create_entry(
                    actor,
                    CreateEntryRequest {
                        kind: entry.kind,
                        title: entry.title,
                        body: entry.body,
                        status: entry.status,
                        tags: entry.tags,
                    },
                )
                .await?;
            state.publish(WsEvent::EntryCreated {
                entry: created.clone(),
            });
            state.publish_latest_activity();
            Ok(IngestOutcome::Entry { entry: created })
        }
        PluginVerbResponse::Update { entry } => {
            let updated = state
                .storage
                .update_entry(
                    actor,
                    entry.id,
                    UpdateEntryRequest {
                        kind: Some(entry.kind),
                        title: Some(entry.title),
                        body: Some(entry.body),
                        status: Some(entry.status),
                    },
                )
                .await?;
            state.publish(WsEvent::EntryUpdated {
                entry: updated.clone(),
            });
            state.publish_latest_activity();
            Ok(IngestOutcome::Entry { entry: updated })
        }
        PluginVerbResponse::Noop => Ok(IngestOutcome::Noop),
    }
}
