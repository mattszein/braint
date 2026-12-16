//! Entry-link persistence — transitional 0.1 storage module.

use braint_proto::{EntityId, EntryId, EntryLink, Hlc, LinkType};
use rusqlite::Connection;
use std::str::FromStr;

/// Persist a link between two entries.
pub fn save_link(conn: &Connection, link: &EntryLink) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO entry_links (from_entry_id, to_entry_id, link_type, created_at_ms)
         VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![
            link.from.0.as_bytes(),
            link.to.0.as_bytes(),
            link.link_type.as_str(),
            link.added_hlc.physical_ms() as i64,
        ],
    )?;
    Ok(())
}

/// Delete a specific link.
pub fn delete_link(
    conn: &Connection,
    from: EntryId,
    to: EntryId,
    link_type: LinkType,
) -> rusqlite::Result<bool> {
    let n = conn.execute(
        "DELETE FROM entry_links WHERE from_entry_id = ?1 AND to_entry_id = ?2 AND link_type = ?3",
        rusqlite::params![from.0.as_bytes(), to.0.as_bytes(), link_type.as_str(),],
    )?;
    Ok(n > 0)
}

/// List all links where `entry_id` is either the source or the target.
pub fn list_links_for(conn: &Connection, entry_id: EntryId) -> rusqlite::Result<Vec<EntryLink>> {
    let mut stmt = conn.prepare(
        "SELECT from_entry_id, to_entry_id, link_type, created_at_ms
         FROM entry_links
         WHERE from_entry_id = ?1 OR to_entry_id = ?1",
    )?;
    let rows = stmt.query_map([entry_id.0.as_bytes()], |row| {
        use uuid::Uuid;
        let from_bytes: Vec<u8> = row.get(0)?;
        let to_bytes: Vec<u8> = row.get(1)?;
        let lt_str: String = row.get(2)?;
        let created_at_ms: i64 = row.get(3)?;

        let from = EntityId(Uuid::from_slice(&from_bytes).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Blob, Box::new(e))
        })?);
        let to = EntityId(Uuid::from_slice(&to_bytes).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Blob, Box::new(e))
        })?);
        let link_type = LinkType::from_str(&lt_str).map_err(|_| {
            rusqlite::Error::FromSqlConversionFailure(
                2,
                rusqlite::types::Type::Text,
                Box::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("unknown link_type: {lt_str}"),
                )),
            )
        })?;
        Ok(EntryLink {
            from,
            to,
            link_type,
            added_hlc: Hlc::pack(created_at_ms as u64, 0),
            removed_hlc: None,
        })
    })?;
    let mut result = Vec::new();
    for row in rows {
        result.push(row?);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Storage;

    fn open_test_db() -> Storage {
        let dir = tempfile::tempdir().unwrap();
        Storage::open(&dir.path().join("test.db")).unwrap()
    }

    fn make_entry(storage: &mut Storage, title: &str) -> EntryId {
        use braint_proto::{Entry, EntryKind};
        let hlc = Hlc::pack(1, 0);
        let entry = Entry {
            id: EntryId::generate(),
            kind: EntryKind::Idea,
            title: title.to_string(),
            body: String::new(),
            status: None,
            created_hlc: hlc,
            updated_hlc: hlc,
            deleted_at: None,
            tags: Vec::new(),
        };
        let id = entry.id;
        storage.save(&entry).unwrap();
        id
    }

    #[test]
    fn save_and_list_link() {
        let mut storage = open_test_db();
        let a = make_entry(&mut storage, "A");
        let b = make_entry(&mut storage, "B");

        storage
            .save_link(&EntryLink {
                from: EntityId::from(a),
                to: EntityId::from(b),
                link_type: LinkType::RelatesTo,
                added_hlc: Hlc::pack(1000, 0),
                removed_hlc: None,
            })
            .unwrap();

        let links = storage.list_links_for(a).unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].link_type, LinkType::RelatesTo);

        let links_b = storage.list_links_for(b).unwrap();
        assert_eq!(links_b.len(), 1);
    }

    #[test]
    fn delete_link_removes_row() {
        let mut storage = open_test_db();
        let a = make_entry(&mut storage, "A");
        let b = make_entry(&mut storage, "B");

        storage
            .save_link(&EntryLink {
                from: EntityId::from(a),
                to: EntityId::from(b),
                link_type: LinkType::Blocks,
                added_hlc: Hlc::pack(2000, 0),
                removed_hlc: None,
            })
            .unwrap();

        let removed = storage.delete_link(a, b, LinkType::Blocks).unwrap();
        assert!(removed);
        assert!(storage.list_links_for(a).unwrap().is_empty());
    }

    #[test]
    fn delete_nonexistent_link_returns_false() {
        let mut storage = open_test_db();
        let a = make_entry(&mut storage, "A");
        let b = make_entry(&mut storage, "B");

        let removed = storage.delete_link(a, b, LinkType::RelatesTo).unwrap();
        assert!(!removed);
    }
}
