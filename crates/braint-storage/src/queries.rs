//! Read-only SQLite queries executed over `ReadPool` connections.

use crate::error::{Result, StorageError};
use crate::fts::format_fts_query;
use crate::prefix::hex_prefix_bounds;
use braint_core::normalize_tag;
use braint_proto::{
    ActivityRecord, DeviceId, DocumentRef, DocumentRefId, EntityId, Entry, EntryId, EntryKind,
    EntryLink, Hlc, LinkType, SearchQuery, SyncEntityType, SyncOp, SyncOpId, SyncOpKind,
    SyncPeerRecord, TaskStatus, VectorWatermark,
};
use rusqlite::{Connection, OptionalExtension, types::Value};
use std::collections::BTreeMap;
use std::str::FromStr;
use uuid::Uuid;

fn decode_uuid(bytes: &[u8]) -> Result<Uuid> {
    Uuid::from_slice(bytes)
        .map_err(|e| StorageError::InvalidData(format!("invalid uuid blob: {e}")))
}

fn load_tags_for_entries(
    conn: &Connection,
    entry_ids: &[EntryId],
) -> Result<BTreeMap<EntryId, Vec<String>>> {
    let mut map: BTreeMap<EntryId, Vec<String>> = BTreeMap::new();
    if entry_ids.is_empty() {
        return Ok(map);
    }

    let placeholders: Vec<String> = (1..=entry_ids.len()).map(|i| format!("?{i}")).collect();
    let sql = format!(
        "SELECT entry_id, tag FROM entry_tags
         WHERE removed_hlc IS NULL AND entry_id IN ({})
         ORDER BY tag ASC",
        placeholders.join(", ")
    );
    let params: Vec<Value> = entry_ids
        .iter()
        .map(|id| Value::Blob(id.0.as_bytes().to_vec()))
        .collect();

    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(params), |r| {
        let id_bytes: Vec<u8> = r.get(0)?;
        let tag: String = r.get(1)?;
        Ok((id_bytes, tag))
    })?;

    for row in rows {
        let (id_bytes, tag) = row?;
        let eid = EntryId(decode_uuid(&id_bytes)?);
        map.entry(eid).or_default().push(tag);
    }
    Ok(map)
}

fn row_to_entry_without_tags(row: &rusqlite::Row<'_>) -> rusqlite::Result<Entry> {
    let id_bytes: Vec<u8> = row.get(0)?;
    let kind_s: String = row.get(1)?;
    let title: String = row.get(2)?;
    let body: String = row.get(3)?;
    let status_s: Option<String> = row.get(4)?;
    let created_raw: i64 = row.get(5)?;
    let updated_raw: i64 = row.get(6)?;
    let deleted_raw: Option<i64> = row.get(7)?;

    let id = EntryId(Uuid::from_slice(&id_bytes).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Blob, Box::new(e))
    })?);
    let kind = EntryKind::from_str(&kind_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            1,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                e.to_string(),
            )),
        )
    })?;
    let status = status_s
        .as_deref()
        .map(TaskStatus::from_str)
        .transpose()
        .map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(
                4,
                rusqlite::types::Type::Text,
                Box::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    e.to_string(),
                )),
            )
        })?;

    Ok(Entry {
        id,
        kind,
        title,
        body,
        status,
        created_hlc: Hlc::from_i64(created_raw),
        updated_hlc: Hlc::from_i64(updated_raw),
        deleted_at: deleted_raw.map(Hlc::from_i64),
        tags: Vec::new(),
    })
}

/// Fetch one active entry by exact [`EntryId`].
pub fn get_entry(conn: &Connection, id: EntryId) -> Result<Option<Entry>> {
    let mut entry = conn
        .query_row(
            "SELECT id, kind, title, body, status, created_hlc, updated_hlc, deleted_hlc
             FROM entries WHERE id = ?1 AND deleted_hlc IS NULL",
            [id.0.as_bytes().as_slice()],
            row_to_entry_without_tags,
        )
        .optional()?;

    if let Some(ref mut e) = entry {
        let mut tags_map = load_tags_for_entries(conn, &[e.id])?;
        e.tags = tags_map.remove(&e.id).unwrap_or_default();
    }
    Ok(entry)
}

/// Resolve a hex UUID prefix (e.g., `"a1b2c3"`) to an active [`EntryId`].
///
/// Rejects invalid hex prefixes and ambiguous prefixes matching more than one active entry.
pub fn resolve_id_prefix(conn: &Connection, prefix: &str) -> Result<EntryId> {
    let (min_b, max_b) = hex_prefix_bounds(prefix)?;
    let mut stmt = conn.prepare(
        "SELECT id FROM entries
         WHERE id >= ?1 AND id <= ?2 AND deleted_hlc IS NULL
         LIMIT 2",
    )?;
    let rows = stmt.query_map(rusqlite::params![min_b.as_slice(), max_b.as_slice()], |r| {
        r.get::<_, Vec<u8>>(0)
    })?;

    let mut matches = Vec::new();
    for row in rows {
        matches.push(EntryId(decode_uuid(&row?)?));
    }

    match matches.len() {
        0 => Err(StorageError::NotFound(format!("entry prefix '{prefix}'"))),
        1 => Ok(matches[0]),
        count => Err(StorageError::AmbiguousPrefix {
            prefix: prefix.to_string(),
            count,
        }),
    }
}

/// Query active entries with optional FTS5 full-text match and normalized tag/field filters.
pub fn list_entries(conn: &Connection, query: &SearchQuery) -> Result<Vec<Entry>> {
    let mut conditions = vec!["e.deleted_hlc IS NULL".to_string()];
    let mut params: Vec<Value> = Vec::new();
    let mut from_clause = "FROM entries e".to_string();
    let mut order_by = "ORDER BY e.updated_hlc DESC, e.id DESC".to_string();

    if let Some(ref raw_q) = query.q
        && let Some(fts_expr) = format_fts_query(raw_q)
    {
        params.push(Value::Text(fts_expr));
        let idx = params.len();
        from_clause =
            "FROM entries e JOIN search_fts f ON f.entity_id = lower(hex(e.id))".to_string();
        conditions.push("f.entity_type = 'entry'".to_string());
        conditions.push(format!("search_fts MATCH ?{idx}"));
        order_by = "ORDER BY bm25(search_fts), e.updated_hlc DESC".to_string();
    }

    if let Some(kind) = query.kind {
        params.push(Value::Text(kind.as_str().to_string()));
        conditions.push(format!("e.kind = ?{}", params.len()));
    }

    if let Some(status) = query.status {
        params.push(Value::Text(status.as_str().to_string()));
        conditions.push(format!("e.status = ?{}", params.len()));
    }

    if let Some(since_hlc) = query.since_hlc {
        params.push(Value::Integer(since_hlc.as_i64()));
        conditions.push(format!("e.updated_hlc >= ?{}", params.len()));
    }

    if let Some(ref proj) = query.project
        && let Some(norm) = normalize_tag(&format!("project:{proj}"))
    {
        params.push(Value::Text(norm));
        conditions.push(format!(
            "EXISTS (SELECT 1 FROM entry_tags t WHERE t.entry_id = e.id AND t.removed_hlc IS NULL AND t.tag = ?{})",
            params.len()
        ));
    }

    if let Some(ref when) = query.when
        && let Some(norm) = normalize_tag(&format!("when:{when}"))
    {
        params.push(Value::Text(norm));
        conditions.push(format!(
            "EXISTS (SELECT 1 FROM entry_tags t WHERE t.entry_id = e.id AND t.removed_hlc IS NULL AND t.tag = ?{})",
            params.len()
        ));
    }

    for tag in &query.tags {
        if let Some(norm) = normalize_tag(tag) {
            params.push(Value::Text(norm));
            conditions.push(format!(
                "EXISTS (SELECT 1 FROM entry_tags t WHERE t.entry_id = e.id AND t.removed_hlc IS NULL AND t.tag = ?{})",
                params.len()
            ));
        }
    }

    if query.untriaged {
        conditions.push(
            "NOT EXISTS (SELECT 1 FROM entry_tags t WHERE t.entry_id = e.id AND t.removed_hlc IS NULL AND t.tag >= 'project:' AND t.tag < 'project;')"
                .to_string(),
        );
    }

    let limit_clause = match query.limit {
        Some(lim) => {
            params.push(Value::Integer(lim as i64));
            format!("LIMIT ?{}", params.len())
        }
        None => String::new(),
    };

    let sql = format!(
        "SELECT e.id, e.kind, e.title, e.body, e.status, e.created_hlc, e.updated_hlc, e.deleted_hlc
         {from_clause}
         WHERE {}
         {order_by}
         {limit_clause}",
        conditions.join(" AND ")
    );

    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(
        rusqlite::params_from_iter(params),
        row_to_entry_without_tags,
    )?;
    let mut entries = Vec::new();
    for row in rows {
        entries.push(row?);
    }

    let ids: Vec<EntryId> = entries.iter().map(|e| e.id).collect();
    let mut tags_map = load_tags_for_entries(conn, &ids)?;
    for entry in &mut entries {
        entry.tags = tags_map.remove(&entry.id).unwrap_or_default();
    }

    Ok(entries)
}

/// List all active recurring `Task` templates via the indexed `entry_tags(tag)` range scan.
pub fn list_recurring_templates(conn: &Connection) -> Result<Vec<Entry>> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT e.id, e.kind, e.title, e.body, e.status, e.created_hlc, e.updated_hlc, e.deleted_hlc
         FROM entry_tags t
         JOIN entries e ON e.id = t.entry_id
         WHERE t.removed_hlc IS NULL
           AND t.tag >= 'repeat:'
           AND t.tag < 'repeat;'
           AND e.kind = 'task'
           AND e.deleted_hlc IS NULL
         ORDER BY e.created_hlc ASC",
    )?;
    let rows = stmt.query_map([], row_to_entry_without_tags)?;
    let mut entries = Vec::new();
    for row in rows {
        entries.push(row?);
    }

    let ids: Vec<EntryId> = entries.iter().map(|e| e.id).collect();
    let mut tags_map = load_tags_for_entries(conn, &ids)?;
    for entry in &mut entries {
        entry.tags = tags_map.remove(&entry.id).unwrap_or_default();
    }

    Ok(entries)
}

/// List all active links involving `entity_id` (outgoing or incoming).
pub fn list_links(conn: &Connection, entity_id: EntityId) -> Result<Vec<EntryLink>> {
    let mut stmt = conn.prepare(
        "SELECT from_id, to_id, link_type, added_hlc, removed_hlc
         FROM entry_links
         WHERE removed_hlc IS NULL AND (from_id = ?1 OR to_id = ?1)
         ORDER BY added_hlc ASC",
    )?;
    let rows = stmt.query_map([entity_id.0.as_bytes().as_slice()], |r| {
        let from_b: Vec<u8> = r.get(0)?;
        let to_b: Vec<u8> = r.get(1)?;
        let lt_s: String = r.get(2)?;
        let added_raw: i64 = r.get(3)?;
        let removed_raw: Option<i64> = r.get(4)?;
        Ok((from_b, to_b, lt_s, added_raw, removed_raw))
    })?;

    let mut links = Vec::new();
    for row in rows {
        let (from_b, to_b, lt_s, added_raw, removed_raw) = row?;
        let link_type = LinkType::from_str(&lt_s)
            .map_err(|e| StorageError::InvalidData(format!("bad link_type: {e}")))?;
        links.push(EntryLink {
            from: EntityId(decode_uuid(&from_b)?),
            to: EntityId(decode_uuid(&to_b)?),
            link_type,
            added_hlc: Hlc::from_i64(added_raw),
            removed_hlc: removed_raw.map(Hlc::from_i64),
        });
    }
    Ok(links)
}

fn row_to_doc_ref(row: &rusqlite::Row<'_>) -> rusqlite::Result<DocumentRef> {
    let id_b: Vec<u8> = row.get(0)?;
    let provider: String = row.get(1)?;
    let uri: String = row.get(2)?;
    let title: String = row.get(3)?;
    let mime_type: String = row.get(4)?;
    let content_hash: Option<String> = row.get(5)?;
    let summary: String = row.get(6)?;
    let updated_raw: i64 = row.get(7)?;
    let deleted_raw: Option<i64> = row.get(8)?;

    let id = DocumentRefId(Uuid::from_slice(&id_b).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Blob, Box::new(e))
    })?);

    Ok(DocumentRef {
        id,
        provider,
        uri,
        title,
        mime_type,
        content_hash,
        summary,
        updated_hlc: Hlc::from_i64(updated_raw),
        deleted_at: deleted_raw.map(Hlc::from_i64),
    })
}

/// Fetch an active [`DocumentRef`] by exact ID.
pub fn get_doc_ref(conn: &Connection, id: DocumentRefId) -> Result<Option<DocumentRef>> {
    Ok(conn
        .query_row(
            "SELECT id, provider, uri, title, mime_type, content_hash, summary, updated_hlc, deleted_hlc
             FROM document_refs WHERE id = ?1 AND deleted_hlc IS NULL",
            [id.0.as_bytes().as_slice()],
            row_to_doc_ref,
        )
        .optional()?)
}

/// Fetch an active [`DocumentRef`] by `(provider, uri)`.
pub fn get_doc_ref_by_provider_uri(
    conn: &Connection,
    provider: &str,
    uri: &str,
) -> Result<Option<DocumentRef>> {
    Ok(conn
        .query_row(
            "SELECT id, provider, uri, title, mime_type, content_hash, summary, updated_hlc, deleted_hlc
             FROM document_refs WHERE provider = ?1 AND uri = ?2 AND deleted_hlc IS NULL
             LIMIT 1",
            rusqlite::params![provider, uri],
            row_to_doc_ref,
        )
        .optional()?)
}

/// Resolve a hex UUID prefix (e.g., `"a1b2c3"`) to an active [`DocumentRefId`].
pub fn resolve_doc_ref_id_prefix(conn: &Connection, prefix: &str) -> Result<DocumentRefId> {
    let (min_b, max_b) = hex_prefix_bounds(prefix)?;
    let mut stmt = conn.prepare(
        "SELECT id FROM document_refs
         WHERE id >= ?1 AND id <= ?2 AND deleted_hlc IS NULL
         LIMIT 2",
    )?;
    let rows = stmt.query_map(rusqlite::params![min_b.as_slice(), max_b.as_slice()], |r| {
        r.get::<_, Vec<u8>>(0)
    })?;

    let mut matches = Vec::new();
    for row in rows {
        matches.push(DocumentRefId(decode_uuid(&row?)?));
    }

    match matches.len() {
        0 => Err(StorageError::NotFound(format!(
            "document prefix '{prefix}'"
        ))),
        1 => Ok(matches[0]),
        count => Err(StorageError::AmbiguousPrefix {
            prefix: prefix.to_string(),
            count,
        }),
    }
}

/// List active [`DocumentRef`] rows filtered by optional provider and FTS5 query.
pub fn list_doc_refs(
    conn: &Connection,
    provider: Option<&str>,
    q: Option<&str>,
) -> Result<Vec<DocumentRef>> {
    let mut conditions = vec!["d.deleted_hlc IS NULL".to_string()];
    let mut params: Vec<Value> = Vec::new();
    let mut from_clause = "FROM document_refs d".to_string();
    let mut order_by = "ORDER BY d.updated_hlc DESC".to_string();

    if let Some(raw_q) = q
        && let Some(fts_expr) = format_fts_query(raw_q)
    {
        params.push(Value::Text(fts_expr));
        from_clause =
            "FROM document_refs d JOIN search_fts f ON f.entity_id = lower(hex(d.id))".to_string();
        conditions.push("f.entity_type = 'doc_ref'".to_string());
        conditions.push(format!("search_fts MATCH ?{}", params.len()));
        order_by = "ORDER BY bm25(search_fts), d.updated_hlc DESC".to_string();
    }

    if let Some(prov) = provider {
        params.push(Value::Text(prov.to_string()));
        conditions.push(format!("d.provider = ?{}", params.len()));
    }

    let sql = format!(
        "SELECT d.id, d.provider, d.uri, d.title, d.mime_type, d.content_hash, d.summary, d.updated_hlc, d.deleted_hlc
         {from_clause}
         WHERE {}
         {order_by}",
        conditions.join(" AND ")
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(params), row_to_doc_ref)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// List recent activity records (newest first, optional keyset cursor `before_seq`).
pub fn list_activity(
    conn: &Connection,
    limit: usize,
    before_seq: Option<i64>,
) -> Result<Vec<ActivityRecord>> {
    let mut params: Vec<Value> = Vec::new();
    let where_clause = match before_seq {
        Some(seq) => {
            params.push(Value::Integer(seq));
            format!("WHERE seq < ?{}", params.len())
        }
        None => String::new(),
    };
    params.push(Value::Integer(limit as i64));
    let sql = format!(
        "SELECT seq, ts_ms, device_id, actor, change_type, entity_id, summary
         FROM activity_log
         {where_clause}
         ORDER BY seq DESC
         LIMIT ?{}",
        params.len()
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(params), |r| {
        let seq: i64 = r.get(0)?;
        let ts_ms: i64 = r.get(1)?;
        let dev_b: Vec<u8> = r.get(2)?;
        let actor: String = r.get(3)?;
        let change_type: String = r.get(4)?;
        let ent_b: Vec<u8> = r.get(5)?;
        let summary: String = r.get(6)?;
        Ok((seq, ts_ms, dev_b, actor, change_type, ent_b, summary))
    })?;

    let mut records = Vec::new();
    for row in rows {
        let (seq, ts_ms, dev_b, actor, change_type, ent_b, summary) = row?;
        records.push(ActivityRecord {
            seq,
            ts_ms,
            device_id: DeviceId(decode_uuid(&dev_b)?),
            actor,
            change_type,
            entity_id: EntityId(decode_uuid(&ent_b)?),
            summary,
        });
    }
    Ok(records)
}

/// Get the last spawn date (`YYYY-MM-DD`) for a recurring template, if recorded.
pub fn get_last_spawn_date(conn: &Connection, template_id: EntryId) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT last_spawn_date FROM scheduler_state WHERE template_id = ?1",
            [template_id.0.as_bytes().as_slice()],
            |r| r.get::<_, String>(0),
        )
        .optional()?)
}

/// Compute the local [`VectorWatermark`] (`device_id -> MAX(hlc)`) from `sync_ops`.
pub fn get_watermark(conn: &Connection) -> Result<VectorWatermark> {
    let mut stmt = conn.prepare("SELECT device_id, MAX(hlc) FROM sync_ops GROUP BY device_id")?;
    let rows = stmt.query_map([], |r| {
        let dev_b: Vec<u8> = r.get(0)?;
        let max_hlc: i64 = r.get(1)?;
        Ok((dev_b, max_hlc))
    })?;

    let mut watermark = VectorWatermark::default();
    for row in rows {
        let (dev_b, max_hlc) = row?;
        watermark.advance(DeviceId(decode_uuid(&dev_b)?), Hlc::from_i64(max_hlc));
    }
    Ok(watermark)
}

/// List `sync_ops` unseen by a peer holding `watermark`, ordered by `(hlc, op_id)`.
pub fn list_ops_since(
    conn: &Connection,
    watermark: &VectorWatermark,
    limit: Option<usize>,
) -> Result<Vec<SyncOp>> {
    let mut stmt = conn.prepare(
        "SELECT op_id, device_id, hlc, entity_type, entity_id, payload_json
         FROM sync_ops
         ORDER BY hlc ASC, op_id ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        let op_b: Vec<u8> = r.get(0)?;
        let dev_b: Vec<u8> = r.get(1)?;
        let hlc_raw: i64 = r.get(2)?;
        let entity_type_s: String = r.get(3)?;
        let entity_b: Vec<u8> = r.get(4)?;
        let payload_json: String = r.get(5)?;
        Ok((op_b, dev_b, hlc_raw, entity_type_s, entity_b, payload_json))
    })?;

    let mut ops = Vec::new();
    for row in rows {
        let (op_b, dev_b, hlc_raw, entity_type_s, entity_b, payload_json) = row?;
        let device_id = DeviceId(decode_uuid(&dev_b)?);
        let hlc = Hlc::from_i64(hlc_raw);
        if hlc <= watermark.get(&device_id) {
            continue;
        }
        let entity_type = SyncEntityType::from_str(&entity_type_s)
            .map_err(|e| StorageError::InvalidData(format!("bad entity_type: {e}")))?;
        let kind: SyncOpKind = serde_json::from_str(&payload_json)?;
        ops.push(SyncOp {
            op_id: SyncOpId(decode_uuid(&op_b)?),
            device_id,
            hlc,
            entity_type,
            entity_id: EntityId(decode_uuid(&entity_b)?),
            kind,
        });
        if limit.is_some_and(|max| ops.len() >= max) {
            break;
        }
    }
    Ok(ops)
}

/// Return the highest persisted [`Hlc`] across `sync_ops` so `HlcClock` stays monotonic on restart.
pub fn max_hlc(conn: &Connection) -> Result<Hlc> {
    let raw: Option<i64> = conn.query_row("SELECT MAX(hlc) FROM sync_ops", [], |r| r.get(0))?;
    Ok(raw.map_or(Hlc::ZERO, Hlc::from_i64))
}

/// List persisted peer metadata & watermarks from `sync_peers`.
pub fn list_sync_peers(conn: &Connection) -> Result<Vec<SyncPeerRecord>> {
    let mut stmt = conn.prepare(
        "SELECT device_id, name, endpoint_url, last_pulled_hlc, last_seen_ms
         FROM sync_peers
         ORDER BY last_seen_ms DESC, name ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        let dev_b: Vec<u8> = r.get(0)?;
        let name: String = r.get(1)?;
        let endpoint_url: Option<String> = r.get(2)?;
        let hlc_raw: i64 = r.get(3)?;
        let last_seen_ms: Option<i64> = r.get(4)?;
        Ok((dev_b, name, endpoint_url, hlc_raw, last_seen_ms))
    })?;

    let mut peers = Vec::new();
    for row in rows {
        let (dev_b, name, endpoint_url, hlc_raw, last_seen_ms) = row?;
        peers.push(SyncPeerRecord {
            device_id: DeviceId(decode_uuid(&dev_b)?),
            name,
            endpoint_url,
            last_pulled_hlc: Hlc::from_i64(hlc_raw),
            last_seen_ms,
        });
    }
    Ok(peers)
}
