//! FTS5 query formatting and `search_fts` synchronization helpers.

use crate::error::Result;
use braint_proto::EntityId;
use rusqlite::Transaction;

/// Convert raw user search text into a safe FTS5 `MATCH` expression.
///
/// Quotes each whitespace-separated term so punctuation like hyphens or colons
/// never triggers FTS5 syntax errors, while preserving trailing `*` prefix matching.
pub fn format_fts_query(raw: &str) -> Option<String> {
    let mut parts = Vec::new();
    for token in raw.split_whitespace() {
        let (base, wildcard) = match token.strip_suffix('*') {
            Some(prefix) if !prefix.is_empty() => (prefix, true),
            _ => (token, false),
        };
        let cleaned: String = base.chars().filter(|&c| c != '\0').collect();
        if cleaned.is_empty() {
            continue;
        }
        let escaped = cleaned.replace('"', "\"\"");
        if wildcard {
            parts.push(format!("\"{escaped}\"*"));
        } else {
            parts.push(format!("\"{escaped}\""));
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" "))
    }
}

fn entity_hex(id: EntityId) -> String {
    id.0.simple().to_string()
}

/// Insert or replace an entry's searchable text in `search_fts`.
pub fn upsert_fts(
    tx: &Transaction<'_>,
    entity_id: EntityId,
    entity_type: &str,
    title: &str,
    body: &str,
) -> Result<()> {
    let key = entity_hex(entity_id);
    tx.execute("DELETE FROM search_fts WHERE entity_id = ?1", [&key])?;
    tx.execute(
        "INSERT INTO search_fts (entity_id, entity_type, title, body) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![key, entity_type, title, body],
    )?;
    Ok(())
}

/// Remove an entity from `search_fts` (called on soft delete).
pub fn delete_fts(tx: &Transaction<'_>, entity_id: EntityId) -> Result<()> {
    let key = entity_hex(entity_id);
    tx.execute("DELETE FROM search_fts WHERE entity_id = ?1", [&key])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_plain_hyphenated_and_prefix_terms() {
        assert_eq!(format_fts_query("   "), None);
        assert_eq!(
            format_fts_query("sqlite crdt-sync"),
            Some("\"sqlite\" \"crdt-sync\"".to_string())
        );
        assert_eq!(
            format_fts_query("arch* \"quoted\""),
            Some("\"arch\"* \"\"\"quoted\"\"\"".to_string())
        );
    }
}
