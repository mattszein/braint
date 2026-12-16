use braint_proto::{Entry, EntryId, EntryKind, Hlc, TaskStatus};

/// Encode an [`EntryKind`] as the canonical storage string.
pub fn encode_kind(kind: EntryKind) -> &'static str {
    kind.as_str()
}

/// Decode a storage string back into an [`EntryKind`].
pub fn decode_kind(s: &str) -> Option<EntryKind> {
    match s {
        "idea" | "capture" => Some(EntryKind::Idea),
        "task" | "todo" => Some(EntryKind::Task),
        "note" => Some(EntryKind::Note),
        _ => None,
    }
}

/// Bind entry fields to transitional 0.1 SQLite parameters (columns 1-12).
pub fn bind_entry(entry: &Entry) -> [rusqlite::types::Value; 12] {
    use rusqlite::types::Value;

    let tags_json = serde_json::to_string(&entry.tags).unwrap_or_else(|_| "[]".to_string());
    let extra_json = serde_json::to_string(&(entry.status, &entry.body))
        .unwrap_or_else(|_| "[null,\"\"]".into());
    let project_str = entry.first_project().map(str::to_string);
    let nil_device = uuid::Uuid::nil().as_bytes().to_vec();

    [
        Value::Blob(entry.id.0.as_bytes().to_vec()),
        Value::Text(encode_kind(entry.kind).to_string()),
        Value::Text(entry.title.clone()),
        Value::Integer(entry.created_hlc.physical_ms() as i64),
        Value::Integer(entry.created_hlc.logical() as i64),
        Value::Blob(nil_device.clone()),
        Value::Integer(entry.updated_hlc.physical_ms() as i64),
        Value::Integer(entry.updated_hlc.logical() as i64),
        Value::Blob(nil_device),
        match project_str {
            Some(s) => Value::Text(s),
            None => Value::Null,
        },
        Value::Text(tags_json),
        Value::Text(extra_json),
    ]
}

/// Reconstruct an [`Entry`] from a transitional 0.1 SQLite row (columns 0-11).
pub fn row_to_entry(row: &rusqlite::Row) -> rusqlite::Result<Entry> {
    use uuid::Uuid;

    let id_bytes: Vec<u8> = row.get(0)?;
    let kind_str: String = row.get(1)?;
    let title: String = row.get(2)?;
    let created_ms: i64 = row.get(3)?;
    let created_logical: i64 = row.get(4)?;
    let updated_ms: i64 = row.get(6)?;
    let updated_logical: i64 = row.get(7)?;
    let tags_json: String = row.get(10)?;
    let extra_json: String = row.get(11)?;

    let id = EntryId(Uuid::from_slice(&id_bytes).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Blob, Box::new(e))
    })?);

    let kind = decode_kind(&kind_str).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            1,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("unknown kind: {kind_str}"),
            )),
        )
    })?;

    let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
    let (status, body): (Option<TaskStatus>, String) =
        serde_json::from_str(&extra_json).unwrap_or((None, String::new()));

    Ok(Entry {
        id,
        kind,
        title,
        body,
        status,
        created_hlc: Hlc::pack(created_ms as u64, created_logical as u16),
        updated_hlc: Hlc::pack(updated_ms as u64, updated_logical as u16),
        deleted_at: None,
        tags,
    })
}
