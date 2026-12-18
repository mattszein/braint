//! Single-transaction local writes and deterministic CRDT remote op application.

use crate::error::{Result, StorageError};
use crate::fts::{delete_fts, upsert_fts};
use braint_core::merge::{
    DocRefState, EntryState, LinkState, TagState, merge_doc_ref_op, merge_entry_op, merge_link_op,
    merge_tag_op,
};
use braint_core::{HlcClock, normalize_tag};
use braint_proto::{
    CreateEntryRequest, DeviceId, DocumentRef, DocumentRefId, EntityId, Entry, EntryId, EntryKind,
    EntryLink, FieldHlcs, Hlc, HlcStamp, LinkDirection, LinkType, SyncOp, SyncOpId, SyncOpKind,
    SyncPeerRecord, TagPatchRequest, TaskStatus, UpdateEntryRequest,
};
use rusqlite::{Connection, OptionalExtension, Transaction};
use std::collections::BTreeSet;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn decode_uuid(bytes: &[u8]) -> Result<Uuid> {
    Uuid::from_slice(bytes)
        .map_err(|e| StorageError::InvalidData(format!("invalid uuid blob: {e}")))
}

fn record_activity(
    tx: &Transaction<'_>,
    device_id: DeviceId,
    actor: &str,
    change_type: &str,
    entity_id: EntityId,
    summary: &str,
) -> Result<()> {
    let preview: String = summary.chars().take(120).collect();
    tx.execute(
        "INSERT INTO activity_log (ts_ms, device_id, actor, change_type, entity_id, summary)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        rusqlite::params![
            now_ms(),
            device_id.0.as_bytes().as_slice(),
            actor,
            change_type,
            entity_id.0.as_bytes().as_slice(),
            preview,
        ],
    )?;
    Ok(())
}

fn insert_sync_op(tx: &Transaction<'_>, op: &SyncOp) -> Result<()> {
    let payload_json = serde_json::to_string(&op.kind)?;
    tx.execute(
        "INSERT INTO sync_ops (op_id, device_id, hlc, entity_type, entity_id, op_kind, payload_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![
            op.op_id.0.as_bytes().as_slice(),
            op.device_id.0.as_bytes().as_slice(),
            op.hlc.as_i64(),
            op.entity_type.as_str(),
            op.entity_id.0.as_bytes().as_slice(),
            op.kind.kind_name(),
            payload_json,
        ],
    )?;
    Ok(())
}

fn load_entry_state(tx: &Transaction<'_>, id: EntryId) -> Result<Option<EntryState>> {
    let row = tx
        .query_row(
            "SELECT kind, title, body, status, created_hlc, updated_hlc, deleted_hlc, field_hlcs
             FROM entries WHERE id = ?1",
            [id.0.as_bytes().as_slice()],
            |r| {
                let kind_s: String = r.get(0)?;
                let title: String = r.get(1)?;
                let body: String = r.get(2)?;
                let status_s: Option<String> = r.get(3)?;
                let created_raw: i64 = r.get(4)?;
                let updated_raw: i64 = r.get(5)?;
                let deleted_raw: Option<i64> = r.get(6)?;
                let field_hlcs_json: String = r.get(7)?;
                Ok((
                    kind_s,
                    title,
                    body,
                    status_s,
                    created_raw,
                    updated_raw,
                    deleted_raw,
                    field_hlcs_json,
                ))
            },
        )
        .optional()?;

    let Some((
        kind_s,
        title,
        body,
        status_s,
        created_raw,
        updated_raw,
        deleted_raw,
        field_hlcs_json,
    )) = row
    else {
        return Ok(None);
    };

    let kind = EntryKind::from_str(&kind_s)
        .map_err(|e| StorageError::InvalidData(format!("bad entry kind: {e}")))?;
    let status = status_s
        .as_deref()
        .map(TaskStatus::from_str)
        .transpose()
        .map_err(|e| StorageError::InvalidData(format!("bad task status: {e}")))?;
    let field_hlcs: FieldHlcs = serde_json::from_str(&field_hlcs_json)?;

    Ok(Some(EntryState {
        id,
        kind,
        title,
        body,
        status,
        created_hlc: Hlc::from_i64(created_raw),
        updated_hlc: Hlc::from_i64(updated_raw),
        deleted_hlc: deleted_raw.map(Hlc::from_i64),
        field_hlcs,
    }))
}

fn load_active_tags(tx: &Transaction<'_>, entry_id: EntryId) -> Result<Vec<String>> {
    let mut stmt = tx.prepare(
        "SELECT tag FROM entry_tags
         WHERE entry_id = ?1 AND removed_hlc IS NULL
         ORDER BY tag ASC",
    )?;
    let rows = stmt.query_map([entry_id.0.as_bytes().as_slice()], |r| {
        r.get::<_, String>(0)
    })?;
    let mut tags = Vec::new();
    for row in rows {
        tags.push(row?);
    }
    Ok(tags)
}

fn normalize_tag_list(tags: &[String]) -> Vec<String> {
    let mut set = BTreeSet::new();
    for t in tags {
        if let Some(norm) = normalize_tag(t) {
            set.insert(norm);
        }
    }
    set.into_iter().collect()
}

fn persist_entry_state(tx: &Transaction<'_>, st: &EntryState, upsert_search: bool) -> Result<()> {
    let field_hlcs_json = serde_json::to_string(&st.field_hlcs)?;
    tx.execute(
        "INSERT INTO entries
         (id, kind, title, body, status, created_hlc, updated_hlc, deleted_hlc, field_hlcs)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(id) DO UPDATE SET
           kind = excluded.kind,
           title = excluded.title,
           body = excluded.body,
           status = excluded.status,
           created_hlc = excluded.created_hlc,
           updated_hlc = excluded.updated_hlc,
           deleted_hlc = excluded.deleted_hlc,
           field_hlcs = excluded.field_hlcs",
        rusqlite::params![
            st.id.0.as_bytes().as_slice(),
            st.kind.as_str(),
            st.title,
            st.body,
            st.status.map(|s| s.as_str().to_string()),
            st.created_hlc.as_i64(),
            st.updated_hlc.as_i64(),
            st.deleted_hlc.map(Hlc::as_i64),
            field_hlcs_json,
        ],
    )?;

    if st.deleted_hlc.is_some() {
        delete_fts(tx, EntityId::from(st.id))?;
    } else if upsert_search {
        upsert_fts(tx, EntityId::from(st.id), "entry", &st.title, &st.body)?;
    }

    Ok(())
}

/// Create an entry + tags + FTS + activity + sync_ops in one atomic transaction.
pub fn create_entry(
    conn: &mut Connection,
    clock: &HlcClock,
    actor: &str,
    req: CreateEntryRequest,
) -> Result<Entry> {
    create_entry_with_id(conn, clock, actor, EntryId::generate(), req)
}

fn create_entry_with_id(
    conn: &mut Connection,
    clock: &HlcClock,
    actor: &str,
    id: EntryId,
    req: CreateEntryRequest,
) -> Result<Entry> {
    let tx = conn.transaction()?;
    let entry = insert_entry_in_tx(&tx, clock, actor, id, req)?;
    tx.commit()?;
    Ok(entry)
}

fn insert_entry_in_tx(
    tx: &Transaction<'_>,
    clock: &HlcClock,
    actor: &str,
    id: EntryId,
    req: CreateEntryRequest,
) -> Result<Entry> {
    let hlc = clock.now();
    let device_id = clock.device_id();
    let stamp = HlcStamp {
        hlc,
        device: device_id,
    };
    let status = if req.kind == EntryKind::Task {
        Some(req.status.unwrap_or(TaskStatus::Open))
    } else {
        None
    };

    let mut field_hlcs = FieldHlcs::new();
    for field in ["kind", "title", "body", "status"] {
        field_hlcs.insert(field.to_string(), stamp);
    }

    let state = EntryState {
        id,
        kind: req.kind,
        title: req.title.clone(),
        body: req.body.clone(),
        status,
        created_hlc: hlc,
        updated_hlc: hlc,
        deleted_hlc: None,
        field_hlcs,
    };

    persist_entry_state(tx, &state, true)?;

    let entity_id = EntityId::from(id);
    insert_sync_op(
        tx,
        &SyncOp {
            op_id: SyncOpId::generate(),
            device_id,
            hlc,
            entity_type: braint_proto::SyncEntityType::Entry,
            entity_id,
            kind: SyncOpKind::CreateEntry {
                kind: req.kind,
                title: req.title.clone(),
                body: req.body.clone(),
                status,
            },
        },
    )?;

    let tags = normalize_tag_list(&req.tags);
    for tag in &tags {
        let tag_hlc = clock.now();
        tx.execute(
            "INSERT INTO entry_tags (entry_id, tag, added_hlc, removed_hlc)
             VALUES (?1, ?2, ?3, NULL)
             ON CONFLICT(entry_id, tag) DO UPDATE SET
               added_hlc = excluded.added_hlc,
               removed_hlc = NULL",
            rusqlite::params![id.0.as_bytes().as_slice(), tag, tag_hlc.as_i64()],
        )?;
        insert_sync_op(
            tx,
            &SyncOp {
                op_id: SyncOpId::generate(),
                device_id,
                hlc: tag_hlc,
                entity_type: braint_proto::SyncEntityType::Tag,
                entity_id,
                kind: SyncOpKind::AddTag { tag: tag.clone() },
            },
        )?;
    }

    record_activity(tx, device_id, actor, "entry_created", entity_id, &req.title)?;
    Ok(state.to_entry(tags))
}

/// Update scalar entry fields + FTS + activity + sync_ops in one transaction.
pub fn update_entry(
    conn: &mut Connection,
    clock: &HlcClock,
    actor: &str,
    id: EntryId,
    patch: UpdateEntryRequest,
) -> Result<Entry> {
    let tx = conn.transaction()?;
    let mut state = load_entry_state(&tx, id)?
        .filter(|s| s.deleted_hlc.is_none())
        .ok_or_else(|| StorageError::NotFound(format!("entry {id}")))?;

    let hlc = clock.now();
    let device_id = clock.device_id();
    let stamp = HlcStamp {
        hlc,
        device: device_id,
    };

    if let Some(kind) = patch.kind {
        state.kind = kind;
        state.field_hlcs.insert("kind".to_string(), stamp);
    }
    if let Some(ref title) = patch.title {
        state.title = title.clone();
        state.field_hlcs.insert("title".to_string(), stamp);
    }
    if let Some(ref body) = patch.body {
        state.body = body.clone();
        state.field_hlcs.insert("body".to_string(), stamp);
    }
    if let Some(status) = patch.status {
        state.status = status;
        state.field_hlcs.insert("status".to_string(), stamp);
    }
    state.updated_hlc = hlc;

    persist_entry_state(&tx, &state, true)?;

    let entity_id = EntityId::from(id);
    insert_sync_op(
        &tx,
        &SyncOp {
            op_id: SyncOpId::generate(),
            device_id,
            hlc,
            entity_type: braint_proto::SyncEntityType::Entry,
            entity_id,
            kind: SyncOpKind::UpdateEntry {
                kind: patch.kind,
                title: patch.title,
                body: patch.body,
                status: patch.status,
            },
        },
    )?;

    record_activity(
        &tx,
        device_id,
        actor,
        "entry_updated",
        entity_id,
        &state.title,
    )?;
    let tags = load_active_tags(&tx, id)?;
    tx.commit()?;
    Ok(state.to_entry(tags))
}

/// Add and/or remove tags on an entry in one atomic transaction.
pub fn patch_tags(
    conn: &mut Connection,
    clock: &HlcClock,
    actor: &str,
    id: EntryId,
    patch: TagPatchRequest,
) -> Result<Entry> {
    let tx = conn.transaction()?;
    let mut state = load_entry_state(&tx, id)?
        .filter(|s| s.deleted_hlc.is_none())
        .ok_or_else(|| StorageError::NotFound(format!("entry {id}")))?;

    let device_id = clock.device_id();
    let entity_id = EntityId::from(id);

    let add_list = normalize_tag_list(&patch.add);
    let remove_list = normalize_tag_list(&patch.remove);

    for tag in &add_list {
        let hlc = clock.now();
        tx.execute(
            "INSERT INTO entry_tags (entry_id, tag, added_hlc, removed_hlc)
             VALUES (?1, ?2, ?3, NULL)
             ON CONFLICT(entry_id, tag) DO UPDATE SET
               added_hlc = excluded.added_hlc,
               removed_hlc = NULL",
            rusqlite::params![id.0.as_bytes().as_slice(), tag, hlc.as_i64()],
        )?;
        insert_sync_op(
            &tx,
            &SyncOp {
                op_id: SyncOpId::generate(),
                device_id,
                hlc,
                entity_type: braint_proto::SyncEntityType::Tag,
                entity_id,
                kind: SyncOpKind::AddTag { tag: tag.clone() },
            },
        )?;
        state.updated_hlc = hlc;
    }

    for tag in &remove_list {
        let hlc = clock.now();
        tx.execute(
            "INSERT INTO entry_tags (entry_id, tag, added_hlc, removed_hlc)
             VALUES (?1, ?2, 0, ?3)
             ON CONFLICT(entry_id, tag) DO UPDATE SET
               removed_hlc = excluded.removed_hlc",
            rusqlite::params![id.0.as_bytes().as_slice(), tag, hlc.as_i64()],
        )?;
        insert_sync_op(
            &tx,
            &SyncOp {
                op_id: SyncOpId::generate(),
                device_id,
                hlc,
                entity_type: braint_proto::SyncEntityType::Tag,
                entity_id,
                kind: SyncOpKind::RemoveTag { tag: tag.clone() },
            },
        )?;
        state.updated_hlc = hlc;
    }

    tx.execute(
        "UPDATE entries SET updated_hlc = ?2 WHERE id = ?1",
        rusqlite::params![id.0.as_bytes().as_slice(), state.updated_hlc.as_i64()],
    )?;
    record_activity(
        &tx,
        device_id,
        actor,
        "tags_updated",
        entity_id,
        &state.title,
    )?;
    let tags = load_active_tags(&tx, id)?;
    tx.commit()?;
    Ok(state.to_entry(tags))
}

/// Soft-delete an entry (setting `deleted_hlc` tombstone) + FTS delete + activity + sync_ops.
pub fn delete_entry(
    conn: &mut Connection,
    clock: &HlcClock,
    actor: &str,
    id: EntryId,
) -> Result<Hlc> {
    let tx = conn.transaction()?;
    let mut state = load_entry_state(&tx, id)?
        .filter(|s| s.deleted_hlc.is_none())
        .ok_or_else(|| StorageError::NotFound(format!("entry {id}")))?;

    let hlc = clock.now();
    let device_id = clock.device_id();
    state.deleted_hlc = Some(hlc);
    state.updated_hlc = hlc;

    persist_entry_state(&tx, &state, false)?;

    let entity_id = EntityId::from(id);
    insert_sync_op(
        &tx,
        &SyncOp {
            op_id: SyncOpId::generate(),
            device_id,
            hlc,
            entity_type: braint_proto::SyncEntityType::Entry,
            entity_id,
            kind: SyncOpKind::DeleteEntry,
        },
    )?;
    record_activity(
        &tx,
        device_id,
        actor,
        "entry_deleted",
        entity_id,
        &state.title,
    )?;
    tx.commit()?;
    Ok(hlc)
}

fn canonicalize(
    from: EntityId,
    to: EntityId,
    direction: LinkDirection,
) -> (EntityId, EntityId, LinkType) {
    let (link_type, swap) = direction.to_canonical();
    if swap {
        (to, from, link_type)
    } else {
        (from, to, link_type)
    }
}

/// Add a canonical directional link + activity + sync_ops in one transaction.
pub fn add_link(
    conn: &mut Connection,
    clock: &HlcClock,
    actor: &str,
    from: EntityId,
    to: EntityId,
    direction: LinkDirection,
) -> Result<EntryLink> {
    let (c_from, c_to, link_type) = canonicalize(from, to, direction);
    let tx = conn.transaction()?;
    let hlc = clock.now();
    let device_id = clock.device_id();

    tx.execute(
        "INSERT INTO entry_links (from_id, to_id, link_type, added_hlc, removed_hlc)
         VALUES (?1, ?2, ?3, ?4, NULL)
         ON CONFLICT(from_id, to_id, link_type) DO UPDATE SET
           added_hlc = excluded.added_hlc,
           removed_hlc = NULL",
        rusqlite::params![
            c_from.0.as_bytes().as_slice(),
            c_to.0.as_bytes().as_slice(),
            link_type.as_str(),
            hlc.as_i64(),
        ],
    )?;

    insert_sync_op(
        &tx,
        &SyncOp {
            op_id: SyncOpId::generate(),
            device_id,
            hlc,
            entity_type: braint_proto::SyncEntityType::Link,
            entity_id: c_from,
            kind: SyncOpKind::AddLink {
                from: c_from,
                to: c_to,
                link_type,
            },
        },
    )?;
    record_activity(
        &tx,
        device_id,
        actor,
        "link_added",
        c_from,
        &format!("{} -> {} ({})", c_from.short(), c_to.short(), link_type),
    )?;
    tx.commit()?;

    Ok(EntryLink {
        from: c_from,
        to: c_to,
        link_type,
        added_hlc: hlc,
        removed_hlc: None,
    })
}

/// Tombstone-remove a canonical link + activity + sync_ops in one transaction.
pub fn remove_link(
    conn: &mut Connection,
    clock: &HlcClock,
    actor: &str,
    from: EntityId,
    to: EntityId,
    direction: LinkDirection,
) -> Result<bool> {
    let (c_from, c_to, link_type) = canonicalize(from, to, direction);
    let tx = conn.transaction()?;
    let hlc = clock.now();
    let device_id = clock.device_id();

    let updated = tx.execute(
        "UPDATE entry_links SET removed_hlc = ?4
         WHERE from_id = ?1 AND to_id = ?2 AND link_type = ?3 AND removed_hlc IS NULL",
        rusqlite::params![
            c_from.0.as_bytes().as_slice(),
            c_to.0.as_bytes().as_slice(),
            link_type.as_str(),
            hlc.as_i64(),
        ],
    )?;

    if updated > 0 {
        insert_sync_op(
            &tx,
            &SyncOp {
                op_id: SyncOpId::generate(),
                device_id,
                hlc,
                entity_type: braint_proto::SyncEntityType::Link,
                entity_id: c_from,
                kind: SyncOpKind::RemoveLink {
                    from: c_from,
                    to: c_to,
                    link_type,
                },
            },
        )?;
        record_activity(
            &tx,
            device_id,
            actor,
            "link_removed",
            c_from,
            &format!("{} -x-> {} ({})", c_from.short(), c_to.short(), link_type),
        )?;
    }

    tx.commit()?;
    Ok(updated > 0)
}

/// Upsert a document reference + FTS + activity + sync_ops in one transaction.
pub fn upsert_doc_ref(
    conn: &mut Connection,
    clock: &HlcClock,
    actor: &str,
    mut doc: DocumentRef,
) -> Result<DocumentRef> {
    let tx = conn.transaction()?;
    let hlc = clock.now();
    let device_id = clock.device_id();
    doc.updated_hlc = hlc;
    doc.deleted_at = None;

    persist_doc_ref_in_tx(&tx, &doc, device_id)?;

    let entity_id = EntityId::from(doc.id);
    insert_sync_op(
        &tx,
        &SyncOp {
            op_id: SyncOpId::generate(),
            device_id,
            hlc,
            entity_type: braint_proto::SyncEntityType::DocRef,
            entity_id,
            kind: SyncOpKind::UpsertDocRef { doc: doc.clone() },
        },
    )?;
    record_activity(
        &tx,
        device_id,
        actor,
        "doc_ref_upserted",
        entity_id,
        &doc.title,
    )?;
    tx.commit()?;
    Ok(doc)
}

/// Soft-delete a document reference + FTS delete + activity + sync_ops in one transaction.
pub fn delete_doc_ref(
    conn: &mut Connection,
    clock: &HlcClock,
    actor: &str,
    id: DocumentRefId,
) -> Result<Hlc> {
    let tx = conn.transaction()?;
    let mut state = load_doc_ref_state(&tx, id)?
        .filter(|s| s.doc.deleted_at.is_none())
        .ok_or_else(|| StorageError::NotFound(format!("doc_ref {id}")))?;

    let hlc = clock.now();
    let device_id = clock.device_id();
    state.doc.deleted_at = Some(hlc);
    state.doc.updated_hlc = hlc;
    state.updated_device = device_id;

    persist_doc_ref_in_tx(&tx, &state.doc, device_id)?;

    let entity_id = EntityId::from(id);
    insert_sync_op(
        &tx,
        &SyncOp {
            op_id: SyncOpId::generate(),
            device_id,
            hlc,
            entity_type: braint_proto::SyncEntityType::DocRef,
            entity_id,
            kind: SyncOpKind::DeleteDocRef,
        },
    )?;
    record_activity(
        &tx,
        device_id,
        actor,
        "doc_ref_deleted",
        entity_id,
        &state.doc.title,
    )?;
    tx.commit()?;
    Ok(hlc)
}

fn persist_doc_ref_in_tx(
    tx: &Transaction<'_>,
    doc: &DocumentRef,
    updated_device: DeviceId,
) -> Result<()> {
    tx.execute(
        "INSERT INTO document_refs
         (id, provider, uri, title, mime_type, content_hash, summary, updated_hlc, updated_device, deleted_hlc)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(id) DO UPDATE SET
           provider = excluded.provider,
           uri = excluded.uri,
           title = excluded.title,
           mime_type = excluded.mime_type,
           content_hash = excluded.content_hash,
           summary = excluded.summary,
           updated_hlc = excluded.updated_hlc,
           updated_device = excluded.updated_device,
           deleted_hlc = excluded.deleted_hlc",
        rusqlite::params![
            doc.id.0.as_bytes().as_slice(),
            doc.provider,
            doc.uri,
            doc.title,
            doc.mime_type,
            doc.content_hash,
            doc.summary,
            doc.updated_hlc.as_i64(),
            updated_device.0.as_bytes().as_slice(),
            doc.deleted_at.map(Hlc::as_i64),
        ],
    )?;

    if doc.deleted_at.is_some() {
        delete_fts(tx, EntityId::from(doc.id))?;
    } else {
        upsert_fts(
            tx,
            EntityId::from(doc.id),
            "doc_ref",
            &doc.title,
            &doc.summary,
        )?;
    }

    Ok(())
}

fn load_doc_ref_state(tx: &Transaction<'_>, id: DocumentRefId) -> Result<Option<DocRefState>> {
    let row = tx
        .query_row(
            "SELECT provider, uri, title, mime_type, content_hash, summary, updated_hlc, updated_device, deleted_hlc
             FROM document_refs WHERE id = ?1",
            [id.0.as_bytes().as_slice()],
            |r| {
                let provider: String = r.get(0)?;
                let uri: String = r.get(1)?;
                let title: String = r.get(2)?;
                let mime_type: String = r.get(3)?;
                let content_hash: Option<String> = r.get(4)?;
                let summary: String = r.get(5)?;
                let updated_hlc: i64 = r.get(6)?;
                let updated_device: Vec<u8> = r.get(7)?;
                let deleted_hlc: Option<i64> = r.get(8)?;
                Ok((
                    provider,
                    uri,
                    title,
                    mime_type,
                    content_hash,
                    summary,
                    updated_hlc,
                    updated_device,
                    deleted_hlc,
                ))
            },
        )
        .optional()?;

    let Some((
        provider,
        uri,
        title,
        mime_type,
        content_hash,
        summary,
        updated_hlc,
        updated_device,
        deleted_hlc,
    )) = row
    else {
        return Ok(None);
    };

    Ok(Some(DocRefState {
        doc: DocumentRef {
            id,
            provider,
            uri,
            title,
            mime_type,
            content_hash,
            summary,
            updated_hlc: Hlc::from_i64(updated_hlc),
            deleted_at: deleted_hlc.map(Hlc::from_i64),
        },
        updated_device: DeviceId(decode_uuid(&updated_device)?),
    }))
}

/// Update `scheduler_state` for a recurring template.
pub fn upsert_scheduler_state(
    conn: &mut Connection,
    template_id: EntryId,
    date_str: &str,
) -> Result<()> {
    conn.execute(
        "INSERT INTO scheduler_state (template_id, last_spawn_date)
         VALUES (?1, ?2)
         ON CONFLICT(template_id) DO UPDATE SET last_spawn_date = excluded.last_spawn_date",
        rusqlite::params![template_id.0.as_bytes().as_slice(), date_str],
    )?;
    Ok(())
}

/// Atomically spawn a recurring task instance, link `parent_of`, and record `scheduler_state`.
pub fn spawn_recurring_instance(
    conn: &mut Connection,
    clock: &HlcClock,
    template_id: EntryId,
    spawn_date: &str,
    instance_id: EntryId,
) -> Result<Entry> {
    let tx = conn.transaction()?;
    let template_state = load_entry_state(&tx, template_id)?
        .filter(|s| s.deleted_hlc.is_none())
        .ok_or_else(|| StorageError::NotFound(format!("template {template_id}")))?;
    let template_tags = load_active_tags(&tx, template_id)?;

    let mut tags: Vec<String> = template_tags
        .into_iter()
        .filter(|t| !t.starts_with("repeat:") && !t.starts_with("when:"))
        .collect();
    tags.push("when:today".to_string());

    let entry = insert_entry_in_tx(
        &tx,
        clock,
        "scheduler",
        instance_id,
        CreateEntryRequest {
            kind: EntryKind::Task,
            title: template_state.title,
            body: template_state.body,
            status: Some(TaskStatus::Open),
            tags,
        },
    )?;

    let link_hlc = clock.now();
    let device_id = clock.device_id();
    let from = EntityId::from(template_id);
    let to = EntityId::from(instance_id);
    tx.execute(
        "INSERT INTO entry_links (from_id, to_id, link_type, added_hlc, removed_hlc)
         VALUES (?1, ?2, 'parent_of', ?3, NULL)
         ON CONFLICT(from_id, to_id, link_type) DO UPDATE SET
           added_hlc = excluded.added_hlc,
           removed_hlc = NULL",
        rusqlite::params![
            from.0.as_bytes().as_slice(),
            to.0.as_bytes().as_slice(),
            link_hlc.as_i64(),
        ],
    )?;
    insert_sync_op(
        &tx,
        &SyncOp {
            op_id: SyncOpId::generate(),
            device_id,
            hlc: link_hlc,
            entity_type: braint_proto::SyncEntityType::Link,
            entity_id: from,
            kind: SyncOpKind::AddLink {
                from,
                to,
                link_type: LinkType::ParentOf,
            },
        },
    )?;

    tx.execute(
        "INSERT INTO scheduler_state (template_id, last_spawn_date)
         VALUES (?1, ?2)
         ON CONFLICT(template_id) DO UPDATE SET last_spawn_date = excluded.last_spawn_date",
        rusqlite::params![template_id.0.as_bytes().as_slice(), spawn_date],
    )?;

    tx.commit()?;
    Ok(entry)
}

/// Ensure a placeholder `entries` row exists if a tag op arrives out-of-order before `CreateEntry`.
fn ensure_entry_stub_for_tag(tx: &Transaction<'_>, entry_id: EntryId) -> Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO entries
         (id, kind, title, body, status, created_hlc, updated_hlc, deleted_hlc, field_hlcs)
         VALUES (?1, 'note', '', '', NULL, 0, 0, NULL, '{}')",
        [entry_id.0.as_bytes().as_slice()],
    )?;
    Ok(())
}

/// Result returned when applying remote sync operations.
#[derive(Debug, Clone, Default)]
pub struct ApplyOpsOutcome {
    pub applied: usize,
    pub applied_ops: Vec<SyncOp>,
}

/// Apply remote sync ops deterministically and idempotently in a single SQLite transaction.
///
/// Returns the count and exact list of newly applied operations (duplicates skipped).
pub fn apply_remote_ops_detailed(
    conn: &mut Connection,
    clock: &HlcClock,
    ops: Vec<SyncOp>,
) -> Result<ApplyOpsOutcome> {
    let tx = conn.transaction()?;
    let mut applied_ops = Vec::new();

    for op in ops {
        let already_applied: bool = tx
            .query_row(
                "SELECT 1 FROM sync_ops WHERE op_id = ?1",
                [op.op_id.0.as_bytes().as_slice()],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if already_applied {
            continue;
        }

        clock.receive(op.hlc)?;

        match &op.kind {
            SyncOpKind::CreateEntry { .. }
            | SyncOpKind::UpdateEntry { .. }
            | SyncOpKind::DeleteEntry => {
                let entry_id = op.entity_id.as_entry_id();
                let current = load_entry_state(&tx, entry_id)?;
                if let Some(next) = merge_entry_op(current, &op)? {
                    persist_entry_state(&tx, &next, true)?;
                }
            }
            SyncOpKind::AddTag { tag } | SyncOpKind::RemoveTag { tag } => {
                let entry_id = op.entity_id.as_entry_id();
                ensure_entry_stub_for_tag(&tx, entry_id)?;
                let current = tx
                    .query_row(
                        "SELECT added_hlc, removed_hlc FROM entry_tags WHERE entry_id = ?1 AND tag = ?2",
                        rusqlite::params![entry_id.0.as_bytes().as_slice(), tag],
                        |r| {
                            let added: i64 = r.get(0)?;
                            let removed: Option<i64> = r.get(1)?;
                            Ok(TagState {
                                added_hlc: Hlc::from_i64(added),
                                removed_hlc: removed.map(Hlc::from_i64),
                            })
                        },
                    )
                    .optional()?;

                if let Some(next) = merge_tag_op(current, &op)? {
                    tx.execute(
                        "INSERT INTO entry_tags (entry_id, tag, added_hlc, removed_hlc)
                         VALUES (?1, ?2, ?3, ?4)
                         ON CONFLICT(entry_id, tag) DO UPDATE SET
                           added_hlc = excluded.added_hlc,
                           removed_hlc = excluded.removed_hlc",
                        rusqlite::params![
                            entry_id.0.as_bytes().as_slice(),
                            tag,
                            next.added_hlc.as_i64(),
                            next.removed_hlc.map(Hlc::as_i64),
                        ],
                    )?;
                }
            }
            SyncOpKind::AddLink {
                from,
                to,
                link_type,
            }
            | SyncOpKind::RemoveLink {
                from,
                to,
                link_type,
            } => {
                let current = tx
                    .query_row(
                        "SELECT added_hlc, removed_hlc FROM entry_links
                         WHERE from_id = ?1 AND to_id = ?2 AND link_type = ?3",
                        rusqlite::params![
                            from.0.as_bytes().as_slice(),
                            to.0.as_bytes().as_slice(),
                            link_type.as_str(),
                        ],
                        |r| {
                            let added: i64 = r.get(0)?;
                            let removed: Option<i64> = r.get(1)?;
                            Ok(LinkState {
                                added_hlc: Hlc::from_i64(added),
                                removed_hlc: removed.map(Hlc::from_i64),
                            })
                        },
                    )
                    .optional()?;

                if let Some(next) = merge_link_op(current, &op)? {
                    tx.execute(
                        "INSERT INTO entry_links (from_id, to_id, link_type, added_hlc, removed_hlc)
                         VALUES (?1, ?2, ?3, ?4, ?5)
                         ON CONFLICT(from_id, to_id, link_type) DO UPDATE SET
                           added_hlc = excluded.added_hlc,
                           removed_hlc = excluded.removed_hlc",
                        rusqlite::params![
                            from.0.as_bytes().as_slice(),
                            to.0.as_bytes().as_slice(),
                            link_type.as_str(),
                            next.added_hlc.as_i64(),
                            next.removed_hlc.map(Hlc::as_i64),
                        ],
                    )?;
                }
            }
            SyncOpKind::UpsertDocRef { .. } | SyncOpKind::DeleteDocRef => {
                let doc_id = op.entity_id.as_doc_ref_id();
                let current = load_doc_ref_state(&tx, doc_id)?;
                if let Some(next) = merge_doc_ref_op(current, &op)? {
                    persist_doc_ref_in_tx(&tx, &next.doc, next.updated_device)?;
                }
            }
        }

        insert_sync_op(&tx, &op)?;
        applied_ops.push(op);
    }

    tx.commit()?;
    Ok(ApplyOpsOutcome {
        applied: applied_ops.len(),
        applied_ops,
    })
}

/// Apply remote sync ops deterministically and idempotently in a single SQLite transaction.
///
/// Returns the number of newly applied operations.
pub fn apply_remote_ops(
    conn: &mut Connection,
    clock: &HlcClock,
    ops: Vec<SyncOp>,
) -> Result<usize> {
    Ok(apply_remote_ops_detailed(conn, clock, ops)?.applied)
}

/// Insert or update peer metadata and watermark in `sync_peers`.
pub fn upsert_sync_peer(conn: &mut Connection, peer: &SyncPeerRecord) -> Result<()> {
    conn.execute(
        "INSERT INTO sync_peers (device_id, name, endpoint_url, last_pulled_hlc, last_seen_ms)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(device_id) DO UPDATE SET
           name = excluded.name,
           endpoint_url = COALESCE(excluded.endpoint_url, sync_peers.endpoint_url),
           last_pulled_hlc = MAX(sync_peers.last_pulled_hlc, excluded.last_pulled_hlc),
           last_seen_ms = COALESCE(excluded.last_seen_ms, sync_peers.last_seen_ms)",
        rusqlite::params![
            peer.device_id.0.as_bytes().as_slice(),
            peer.name,
            peer.endpoint_url,
            peer.last_pulled_hlc.as_i64(),
            peer.last_seen_ms,
        ],
    )?;
    Ok(())
}
