//! Storage module — SQLite persistence for the daemon.
//!
//! Starts as a module inside daemon. Promote to its own crate later if it earns it.
//! This is the ONLY place in the daemon that knows about rusqlite.

mod connection;
pub mod entry;
pub mod link;
pub mod migrations;
mod query;

use braint_proto::{Entry, EntryChange, EntryId, EntryKind, EntryLink, LinkType};
use rusqlite::Connection;
use std::path::Path;

pub struct ActivityRow {
    pub seq: i64,
    pub ts_ms: i64,
    pub change: EntryChange,
    pub entry_id: EntryId,
    pub kind: EntryKind,
    pub body_preview: String,
    pub project: Option<String>,
}

pub use connection::open as open_connection;

/// SQLite-backed entry store.
pub struct Storage {
    conn: Connection,
}

impl Storage {
    /// Open (or create) the database at `path`, running any pending migrations.
    pub fn open(path: &Path) -> crate::error::Result<Self> {
        let mut conn = connection::open(path)?;
        migrations::run(&mut conn)?;
        Ok(Self { conn })
    }

    /// Persist `entry` to the database.
    pub fn save(&mut self, entry: &Entry) -> crate::error::Result<()> {
        let params = entry::bind_entry(entry);
        self.conn.execute(
            "INSERT INTO entries
             (id, kind, body,
              created_at_physical_ms, created_at_logical, created_on_device,
              last_modified_at_physical_ms, last_modified_at_logical, last_modified_on_device,
              project, principal_tags, free_tags)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
            ",
            params,
        )?;
        Ok(())
    }

    /// List entries ordered newest-first. Requires migration 0002 (project/tags columns).
    pub fn list(&self, limit: Option<u64>) -> crate::error::Result<Vec<Entry>> {
        let limit_clause = limit.map(|l| format!("LIMIT {l}")).unwrap_or_default();
        let sql = format!(
            "SELECT id, kind, body,
                    created_at_physical_ms, created_at_logical, created_on_device,
                    last_modified_at_physical_ms, last_modified_at_logical, last_modified_on_device,
                    project, principal_tags, free_tags
             FROM entries ORDER BY created_at_physical_ms DESC, created_at_logical DESC {limit_clause}"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], entry::row_to_entry)?;
        let mut entries = Vec::new();
        for row in rows {
            entries.push(row?);
        }
        Ok(entries)
    }

    /// Update an existing entry in the database.
    ///
    /// Overwrites all mutable fields for the row matching `entry.id`.
    pub fn update(&mut self, entry: &Entry) -> crate::error::Result<()> {
        let params = entry::bind_entry(entry);
        self.conn.execute(
            "UPDATE entries SET
               kind = ?2,
               body = ?3,
               created_at_physical_ms = ?4,
               created_at_logical = ?5,
               created_on_device = ?6,
               last_modified_at_physical_ms = ?7,
               last_modified_at_logical = ?8,
               last_modified_on_device = ?9,
               project = ?10,
               principal_tags = ?11,
               free_tags = ?12
             WHERE id = ?1",
            params,
        )?;
        Ok(())
    }

    /// Delete an entry by id. Returns `true` if a row was removed, `false` if not found.
    pub fn delete(&mut self, id: EntryId) -> crate::error::Result<bool> {
        let n = self
            .conn
            .execute("DELETE FROM entries WHERE id = ?1", [id.0.as_bytes()])?;
        Ok(n > 0)
    }

    /// Record a change event in the append-only activity log.
    pub fn record_activity(
        &mut self,
        change: EntryChange,
        entry: &Entry,
    ) -> crate::error::Result<()> {
        let ts_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        let change_str = match change {
            EntryChange::Created => "created",
            EntryChange::Updated => "updated",
            EntryChange::Deleted => "deleted",
        };
        let body_preview: String = entry.body.chars().take(80).collect();
        let project = entry.project.as_ref().map(|p| p.0.clone());
        self.conn.execute(
            "INSERT INTO activity (ts_ms, change, entry_id, kind, body_preview, project)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                ts_ms,
                change_str,
                entry.id.0.as_bytes(),
                entry::encode_kind(entry.kind),
                body_preview,
                project,
            ],
        )?;
        Ok(())
    }

    /// Return the `seq` of the last inserted activity row, or `None`.
    pub fn last_activity_seq(&self) -> Option<i64> {
        self.conn
            .query_row(
                "SELECT seq FROM activity ORDER BY seq DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .ok()
    }

    /// List the most recent activity rows, newest first.
    pub fn list_activity(&self, limit: usize) -> crate::error::Result<Vec<ActivityRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT seq, ts_ms, change, entry_id, kind, body_preview, project
             FROM activity ORDER BY seq DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], |row| {
            use uuid::Uuid;
            let seq: i64 = row.get(0)?;
            let ts_ms: i64 = row.get(1)?;
            let change_str: String = row.get(2)?;
            let entry_id_bytes: Vec<u8> = row.get(3)?;
            let kind_str: String = row.get(4)?;
            let body_preview: String = row.get(5)?;
            let project: Option<String> = row.get(6)?;

            let change = match change_str.as_str() {
                "created" => EntryChange::Created,
                "updated" => EntryChange::Updated,
                _ => EntryChange::Deleted,
            };
            let entry_id =
                braint_proto::EntryId(Uuid::from_slice(&entry_id_bytes).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        3,
                        rusqlite::types::Type::Blob,
                        Box::new(e),
                    )
                })?);
            let kind = entry::decode_kind(&kind_str).unwrap_or(EntryKind::Idea);
            Ok(ActivityRow {
                seq,
                ts_ms,
                change,
                entry_id,
                kind,
                body_preview,
                project,
            })
        })?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row?);
        }
        Ok(result)
    }

    /// List recurring task templates (Tasks with a `recurring:*` principal tag).
    pub fn list_recurring_templates(&self) -> crate::error::Result<Vec<Entry>> {
        let all = self.list(None)?;
        Ok(all
            .into_iter()
            .filter(|e| {
                e.kind == EntryKind::Task
                    && e.tags
                        .principal
                        .iter()
                        .any(|t| matches!(t, braint_proto::PrincipalTag::Recurring(_)))
            })
            .collect())
    }

    /// Return the last spawn date string for `entry_id`, or `None` if not set.
    pub fn get_last_spawn_date(&self, entry_id: EntryId) -> crate::error::Result<Option<String>> {
        let result = self
            .conn
            .query_row(
                "SELECT last_spawn_date FROM scheduler_state WHERE entry_id = ?1",
                [entry_id.0.as_bytes()],
                |row| row.get::<_, String>(0),
            )
            .ok();
        Ok(result)
    }

    /// Insert or update the scheduler_state row for `entry_id`.
    pub fn upsert_scheduler_state(
        &mut self,
        entry_id: EntryId,
        date_str: &str,
    ) -> crate::error::Result<()> {
        self.conn.execute(
            "INSERT INTO scheduler_state (entry_id, last_spawn_date)
             VALUES (?1, ?2)
             ON CONFLICT(entry_id) DO UPDATE SET last_spawn_date = excluded.last_spawn_date",
            rusqlite::params![entry_id.0.as_bytes(), date_str],
        )?;
        Ok(())
    }

    /// Persist a link between two entries.
    pub fn save_link(&mut self, lnk: &EntryLink) -> crate::error::Result<()> {
        link::save_link(&self.conn, lnk)?;
        Ok(())
    }

    /// Delete a specific link. Returns `true` if the row existed.
    pub fn delete_link(
        &mut self,
        from: EntryId,
        to: EntryId,
        link_type: LinkType,
    ) -> crate::error::Result<bool> {
        Ok(link::delete_link(&self.conn, from, to, link_type)?)
    }

    /// List all links involving `entry_id` (either end).
    pub fn list_links_for(&self, entry_id: EntryId) -> crate::error::Result<Vec<EntryLink>> {
        Ok(link::list_links_for(&self.conn, entry_id)?)
    }

    /// Retrieve an entry by id, or `None` if it does not exist.
    pub fn get(&self, id: EntryId) -> crate::error::Result<Option<Entry>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, body,
                    created_at_physical_ms, created_at_logical, created_on_device,
                    last_modified_at_physical_ms, last_modified_at_logical, last_modified_on_device,
                    project, principal_tags, free_tags
             FROM entries WHERE id = ?1",
        )?;
        let mut rows = stmt.query([id.0.as_bytes()])?;
        match rows.next()? {
            Some(row) => Ok(Some(entry::row_to_entry(row)?)),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use braint_proto::{DeviceId, Entry, EntryChange, EntryId, EntryKind, HybridLogicalClock};

    fn test_entry() -> Entry {
        let device = DeviceId::generate();
        let hlc = HybridLogicalClock {
            physical_ms: 1,
            logical: 0,
            device_id: device,
        };
        Entry {
            id: EntryId::generate(),
            kind: EntryKind::Idea,
            body: "test".to_string(),
            created_at: hlc,
            created_on_device: device,
            last_modified_at: hlc,
            last_modified_on_device: device,
            project: None,
            tags: Default::default(),
        }
    }

    #[test]
    fn save_and_get_roundtrip() {
        let tempdir = tempfile::tempdir().unwrap();
        let mut storage = Storage::open(&tempdir.path().join("test.db")).unwrap();
        let entry = test_entry();
        storage.save(&entry).unwrap();
        let fetched = storage.get(entry.id).unwrap().expect("row should exist");
        assert_eq!(fetched.body, entry.body);
        assert_eq!(fetched.kind, entry.kind);
        assert_eq!(fetched.id.0, entry.id.0);
    }

    #[test]
    fn list_returns_all_newest_first() {
        let tempdir = tempfile::tempdir().unwrap();
        let mut storage = Storage::open(&tempdir.path().join("test.db")).unwrap();

        let device = DeviceId::generate();
        let make = |ms: u64, body: &str| {
            let hlc = HybridLogicalClock {
                physical_ms: ms,
                logical: 0,
                device_id: device,
            };
            Entry {
                id: EntryId::generate(),
                kind: EntryKind::Idea,
                body: body.to_string(),
                created_at: hlc,
                created_on_device: device,
                last_modified_at: hlc,
                last_modified_on_device: device,
                project: None,
                tags: Default::default(),
            }
        };

        let e1 = make(1000, "oldest");
        let e2 = make(2000, "middle");
        let e3 = make(3000, "newest");
        storage.save(&e1).unwrap();
        storage.save(&e2).unwrap();
        storage.save(&e3).unwrap();

        let all = storage.list(None).unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].body, "newest");
        assert_eq!(all[1].body, "middle");
        assert_eq!(all[2].body, "oldest");
    }

    #[test]
    fn list_with_limit() {
        let tempdir = tempfile::tempdir().unwrap();
        let mut storage = Storage::open(&tempdir.path().join("test.db")).unwrap();

        let device = DeviceId::generate();
        for ms in [1000u64, 2000, 3000] {
            let hlc = HybridLogicalClock {
                physical_ms: ms,
                logical: 0,
                device_id: device,
            };
            storage
                .save(&Entry {
                    id: EntryId::generate(),
                    kind: EntryKind::Idea,
                    body: format!("entry-{ms}"),
                    created_at: hlc,
                    created_on_device: device,
                    last_modified_at: hlc,
                    last_modified_on_device: device,
                    project: None,
                    tags: Default::default(),
                })
                .unwrap();
        }

        let limited = storage.list(Some(1)).unwrap();
        assert_eq!(limited.len(), 1);
        assert_eq!(limited[0].body, "entry-3000");
    }

    #[test]
    fn list_empty_db() {
        let tempdir = tempfile::tempdir().unwrap();
        let storage = Storage::open(&tempdir.path().join("test.db")).unwrap();
        let entries = storage.list(None).unwrap();
        assert!(entries.is_empty());
    }

    #[test]
    fn record_activity_and_list() {
        let tempdir = tempfile::tempdir().unwrap();
        let mut storage = Storage::open(&tempdir.path().join("test.db")).unwrap();
        let entry = test_entry();

        storage.save(&entry).unwrap();
        storage
            .record_activity(EntryChange::Created, &entry)
            .unwrap();
        storage
            .record_activity(EntryChange::Updated, &entry)
            .unwrap();

        // Simulate delete: record then remove from entries table.
        storage
            .record_activity(EntryChange::Deleted, &entry)
            .unwrap();
        storage.delete(entry.id).unwrap();

        let rows = storage.list_activity(10).unwrap();
        assert_eq!(rows.len(), 3, "three activity rows");

        // list_activity returns newest-first (seq DESC).
        assert!(matches!(rows[0].change, EntryChange::Deleted));
        assert!(matches!(rows[1].change, EntryChange::Updated));
        assert!(matches!(rows[2].change, EntryChange::Created));

        // entry_id survives deletion.
        assert_eq!(rows[0].entry_id.0, entry.id.0);
        assert_eq!(rows[0].kind, entry.kind);
        assert!(!rows[0].body_preview.is_empty());
    }

    #[test]
    fn list_activity_limit() {
        let tempdir = tempfile::tempdir().unwrap();
        let mut storage = Storage::open(&tempdir.path().join("test.db")).unwrap();
        let entry = test_entry();
        storage.save(&entry).unwrap();

        for _ in 0..5 {
            storage
                .record_activity(EntryChange::Updated, &entry)
                .unwrap();
        }

        let rows = storage.list_activity(3).unwrap();
        assert_eq!(rows.len(), 3);
    }

    #[test]
    fn record_activity_body_truncated_at_80() {
        let tempdir = tempfile::tempdir().unwrap();
        let mut storage = Storage::open(&tempdir.path().join("test.db")).unwrap();
        let device = DeviceId::generate();
        let hlc = HybridLogicalClock {
            physical_ms: 1,
            logical: 0,
            device_id: device,
        };
        let long_body = "a".repeat(200);
        let entry = Entry {
            id: EntryId::generate(),
            kind: EntryKind::Idea,
            body: long_body,
            created_at: hlc,
            created_on_device: device,
            last_modified_at: hlc,
            last_modified_on_device: device,
            project: None,
            tags: Default::default(),
        };
        storage.save(&entry).unwrap();
        storage
            .record_activity(EntryChange::Created, &entry)
            .unwrap();

        let rows = storage.list_activity(1).unwrap();
        assert_eq!(rows[0].body_preview.len(), 80);
    }

    #[test]
    fn last_activity_seq_returns_latest() {
        let tempdir = tempfile::tempdir().unwrap();
        let mut storage = Storage::open(&tempdir.path().join("test.db")).unwrap();
        assert!(
            storage.last_activity_seq().is_none(),
            "empty db returns None"
        );

        let entry = test_entry();
        storage.save(&entry).unwrap();
        storage
            .record_activity(EntryChange::Created, &entry)
            .unwrap();
        let seq1 = storage.last_activity_seq().unwrap();
        storage
            .record_activity(EntryChange::Updated, &entry)
            .unwrap();
        let seq2 = storage.last_activity_seq().unwrap();
        assert!(seq2 > seq1, "seq increases monotonically");
    }

    #[test]
    fn list_recurring_templates_filters_correctly() {
        use braint_proto::{
            DeviceId, Entry, EntryId, EntryKind, HybridLogicalClock, PrincipalTag, TagSet,
        };
        let tempdir = tempfile::tempdir().unwrap();
        let mut storage = Storage::open(&tempdir.path().join("test.db")).unwrap();
        let device = DeviceId::generate();
        let hlc = HybridLogicalClock {
            physical_ms: 1,
            logical: 0,
            device_id: device,
        };

        // Task with recurring tag.
        let recurring = Entry {
            id: EntryId::generate(),
            kind: EntryKind::Task,
            body: "take meds".to_string(),
            created_at: hlc,
            created_on_device: device,
            last_modified_at: hlc,
            last_modified_on_device: device,
            project: None,
            tags: TagSet {
                principal: vec![PrincipalTag::Recurring("daily".to_string())],
                free: vec![],
            },
        };
        // Plain idea (should not appear).
        let idea = Entry {
            id: EntryId::generate(),
            kind: EntryKind::Idea,
            body: "explore CRDTs".to_string(),
            created_at: hlc,
            created_on_device: device,
            last_modified_at: hlc,
            last_modified_on_device: device,
            project: None,
            tags: Default::default(),
        };

        storage.save(&recurring).unwrap();
        storage.save(&idea).unwrap();

        let templates = storage.list_recurring_templates().unwrap();
        assert_eq!(templates.len(), 1);
        assert_eq!(templates[0].id, recurring.id);
    }

    #[test]
    fn scheduler_state_upsert_and_get() {
        let tempdir = tempfile::tempdir().unwrap();
        let mut storage = Storage::open(&tempdir.path().join("test.db")).unwrap();
        let entry = test_entry();
        storage.save(&entry).unwrap();

        assert!(storage.get_last_spawn_date(entry.id).unwrap().is_none());

        storage
            .upsert_scheduler_state(entry.id, "2026-05-20")
            .unwrap();
        assert_eq!(
            storage.get_last_spawn_date(entry.id).unwrap().as_deref(),
            Some("2026-05-20")
        );

        // Upsert again with new date.
        storage
            .upsert_scheduler_state(entry.id, "2026-05-21")
            .unwrap();
        assert_eq!(
            storage.get_last_spawn_date(entry.id).unwrap().as_deref(),
            Some("2026-05-21")
        );
    }
}
