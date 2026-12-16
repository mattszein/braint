//! Entry-link persistence — save, delete, and query cross-entry relationships.

use braint_proto::{EntryId, EntryLink, LinkType};
use rusqlite::Connection;

fn encode_link_type(lt: LinkType) -> &'static str {
    match lt {
        LinkType::RelatesTo => "relates_to",
        LinkType::ParentOf => "parent_of",
        LinkType::ChildOf => "child_of",
        LinkType::Blocks => "blocks",
        LinkType::BlockedBy => "blocked_by",
    }
}

fn decode_link_type(s: &str) -> Option<LinkType> {
    match s {
        "relates_to" => Some(LinkType::RelatesTo),
        "parent_of" => Some(LinkType::ParentOf),
        "child_of" => Some(LinkType::ChildOf),
        "blocks" => Some(LinkType::Blocks),
        "blocked_by" => Some(LinkType::BlockedBy),
        _ => None,
    }
}

/// Persist a link between two entries.
pub fn save_link(conn: &Connection, link: &EntryLink) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO entry_links (from_entry_id, to_entry_id, link_type, created_at_ms)
         VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![
            link.from.0.as_bytes(),
            link.to.0.as_bytes(),
            encode_link_type(link.link_type),
            link.created_at_ms as i64,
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
        rusqlite::params![
            from.0.as_bytes(),
            to.0.as_bytes(),
            encode_link_type(link_type),
        ],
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

        let from = braint_proto::EntryId(Uuid::from_slice(&from_bytes).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Blob, Box::new(e))
        })?);
        let to = braint_proto::EntryId(Uuid::from_slice(&to_bytes).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Blob, Box::new(e))
        })?);
        let link_type = decode_link_type(&lt_str).ok_or_else(|| {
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
            created_at_ms: created_at_ms as u64,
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

    fn make_entry(storage: &mut Storage, body: &str) -> EntryId {
        use braint_proto::{DeviceId, Entry, EntryKind, HybridLogicalClock};
        let device = DeviceId::generate();
        let hlc = HybridLogicalClock {
            physical_ms: 1,
            logical: 0,
            device_id: device,
        };
        let entry = Entry {
            id: EntryId::generate(),
            kind: EntryKind::Idea,
            body: body.to_string(),
            created_at: hlc,
            created_on_device: device,
            last_modified_at: hlc,
            last_modified_on_device: device,
            project: None,
            tags: Default::default(),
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
                from: a,
                to: b,
                link_type: LinkType::RelatesTo,
                created_at_ms: 1000,
            })
            .unwrap();

        let links = storage.list_links_for(a).unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].link_type, LinkType::RelatesTo);

        // Bidirectional: link also visible from B side.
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
                from: a,
                to: b,
                link_type: LinkType::Blocks,
                created_at_ms: 2000,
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
