use braint_proto::{
    CreateEntryRequest, DeviceId, DocumentRef, DocumentRefId, EntityId, EntryId, EntryKind, Hlc,
    LinkDirection, LinkType, SearchQuery, SyncEntityType, SyncOp, SyncOpId, SyncOpKind,
    TagPatchRequest, TaskStatus, UpdateEntryRequest, VectorWatermark,
};
use braint_storage::{StorageError, StorageHandle};
use rusqlite::Connection;
use tempfile::TempDir;

fn open_test_storage() -> (TempDir, std::path::PathBuf, StorageHandle) {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("braint.db");
    let handle = StorageHandle::open(&db_path, DeviceId::generate()).unwrap();
    (dir, db_path, handle)
}

#[tokio::test]
async fn create_get_update_entry_roundtrip() {
    let (_dir, _db_path, store) = open_test_storage();

    let created = store
        .create_entry(
            "cli",
            CreateEntryRequest {
                kind: EntryKind::Task,
                title: "Audit firewall rules".into(),
                body: "Check WireGuard and Tailscale ACLs".into(),
                status: None, // should default to Open for tasks
                tags: vec![
                    "project:Homelab".into(),
                    "project:Net".into(),
                    "when:today".into(),
                    "urgent".into(),
                ],
            },
        )
        .await
        .unwrap();

    assert_eq!(created.kind, EntryKind::Task);
    assert_eq!(created.status, Some(TaskStatus::Open));
    assert_eq!(created.projects(), vec!["homelab", "net"]);
    assert!(created.has_tag("#urgent"));
    assert!(created.has_tag("when:today"));

    let fetched = store.get_entry(created.id).unwrap().unwrap();
    assert_eq!(fetched, created);

    let updated = store
        .update_entry(
            "tui",
            created.id,
            UpdateEntryRequest {
                kind: None,
                title: Some("Audit homelab firewall rules".into()),
                body: None,
                status: Some(Some(TaskStatus::Doing)),
            },
        )
        .await
        .unwrap();

    assert_eq!(updated.title, "Audit homelab firewall rules");
    assert_eq!(updated.body, "Check WireGuard and Tailscale ACLs");
    assert_eq!(updated.status, Some(TaskStatus::Doing));
    assert!(updated.updated_hlc > created.updated_hlc);
}

#[tokio::test]
async fn fts5_search_and_combined_filters() {
    let (_dir, _db_path, store) = open_test_storage();

    let e1 = store
        .create_entry(
            "cli",
            CreateEntryRequest {
                kind: EntryKind::Task,
                title: "Implement SQLite FTS5 search".into(),
                body: "Support hyphenated terms like crdt-sync".into(),
                status: Some(TaskStatus::Open),
                tags: vec!["project:braint".into(), "when:today".into(), "#rust".into()],
            },
        )
        .await
        .unwrap();

    let e2 = store
        .create_entry(
            "cli",
            CreateEntryRequest {
                kind: EntryKind::Note,
                title: "Solar battery backup".into(),
                body: "Check LiFePO4 inverter specs".into(),
                status: None,
                tags: vec!["#energy".into()],
            },
        )
        .await
        .unwrap();

    // FTS match across title + body + hyphenated term + prefix wildcard
    let res = store
        .list_entries(&SearchQuery {
            q: Some("crdt-sync".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].id, e1.id);

    let prefix_res = store
        .list_entries(&SearchQuery {
            q: Some("SQLi*".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(prefix_res.len(), 1);
    assert_eq!(prefix_res[0].id, e1.id);

    // Filter by project, when, and tag
    let proj_res = store
        .list_entries(&SearchQuery {
            project: Some("braint".into()),
            when: Some("today".into()),
            tags: vec!["rust".into()],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(proj_res.len(), 1);
    assert_eq!(proj_res[0].id, e1.id);

    // Untriaged (Scratch) filter: only e2 lacks a project:* tag
    let scratch = store
        .list_entries(&SearchQuery {
            untriaged: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(scratch.len(), 1);
    assert_eq!(scratch[0].id, e2.id);

    // since_hlc and limit filters
    let recent = store
        .list_entries(&SearchQuery {
            since_hlc: Some(e2.updated_hlc),
            limit: Some(1),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].id, e2.id);
}

#[tokio::test]
async fn soft_delete_leaves_tombstone_removes_fts_and_preserves_activity() {
    let (_dir, db_path, store) = open_test_storage();

    let created = store
        .create_entry(
            "cli",
            CreateEntryRequest {
                kind: EntryKind::Note,
                title: "Ephemeral secret note".into(),
                body: "searchable token xylophone".into(),
                status: None,
                tags: vec!["project:braint".into()],
            },
        )
        .await
        .unwrap();

    let deleted_hlc = store.delete_entry("cli", created.id).await.unwrap();
    assert!(deleted_hlc > created.created_hlc);

    // Hidden from read queries, FTS5 search, and prefix resolution.
    assert!(store.get_entry(created.id).unwrap().is_none());
    assert!(
        store
            .list_entries(&SearchQuery {
                q: Some("xylophone".into()),
                ..Default::default()
            })
            .unwrap()
            .is_empty()
    );
    let prefix = created.id.short();
    assert!(matches!(
        store.resolve_id_prefix(&prefix),
        Err(StorageError::NotFound(_))
    ));

    // Tombstone row still exists in SQLite `entries` table.
    let conn = Connection::open(&db_path).unwrap();
    let tombstone: Option<i64> = conn
        .query_row(
            "SELECT deleted_hlc FROM entries WHERE id = ?1",
            [created.id.0.as_bytes().as_slice()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tombstone, Some(deleted_hlc.as_i64()));

    // Activity log keeps both entry_created and entry_deleted.
    let activity = store.list_activity(10, None).unwrap();
    assert_eq!(activity.len(), 2);
    assert_eq!(activity[0].change_type, "entry_deleted");
    assert_eq!(activity[1].change_type, "entry_created");
}

#[tokio::test]
async fn tag_or_set_add_remove_readd_and_sync_ops() {
    let (_dir, _db_path, store) = open_test_storage();

    let entry = store
        .create_entry(
            "cli",
            CreateEntryRequest {
                kind: EntryKind::Note,
                title: "Tag lifecycle test".into(),
                body: "".into(),
                status: None,
                tags: vec!["#alpha".into()],
            },
        )
        .await
        .unwrap();

    let after_remove = store
        .patch_tags(
            "cli",
            entry.id,
            TagPatchRequest {
                add: vec!["#beta".into()],
                remove: vec!["#alpha".into()],
            },
        )
        .await
        .unwrap();
    assert_eq!(after_remove.tags, vec!["#beta"]);

    let after_readd = store
        .patch_tags(
            "cli",
            entry.id,
            TagPatchRequest {
                add: vec!["#alpha".into()],
                remove: vec![],
            },
        )
        .await
        .unwrap();
    assert_eq!(after_readd.tags, vec!["#alpha", "#beta"]);

    // Verify sync_ops emitted CreateEntry + AddTag(#alpha) + AddTag(#beta) + RemoveTag(#alpha) + AddTag(#alpha).
    let ops = store
        .list_ops_since(&VectorWatermark::default(), None)
        .unwrap();
    assert_eq!(ops.len(), 5);
    assert_eq!(ops[0].kind.kind_name(), "create_entry");
    assert_eq!(ops[1].kind.kind_name(), "add_tag");
    assert_eq!(ops[2].kind.kind_name(), "add_tag");
    assert_eq!(ops[3].kind.kind_name(), "remove_tag");
    assert_eq!(ops[4].kind.kind_name(), "add_tag");
}

#[tokio::test]
async fn canonical_directional_links_and_tombstones() {
    let (_dir, _db_path, store) = open_test_storage();

    let parent = store
        .create_entry(
            "cli",
            CreateEntryRequest {
                kind: EntryKind::Task,
                title: "Parent".into(),
                body: "".into(),
                status: None,
                tags: vec![],
            },
        )
        .await
        .unwrap();
    let child = store
        .create_entry(
            "cli",
            CreateEntryRequest {
                kind: EntryKind::Task,
                title: "Child".into(),
                body: "".into(),
                status: None,
                tags: vec![],
            },
        )
        .await
        .unwrap();

    // Add via inverse direction `ChildOf` (child -> parent) — must persist canonically as `ParentOf` (parent -> child).
    let link = store
        .add_link(
            "cli",
            EntityId::from(child.id),
            EntityId::from(parent.id),
            LinkDirection::ChildOf,
        )
        .await
        .unwrap();
    assert_eq!(link.link_type, LinkType::ParentOf);
    assert_eq!(link.from, EntityId::from(parent.id));
    assert_eq!(link.to, EntityId::from(child.id));

    assert_eq!(
        store.list_links(EntityId::from(parent.id)).unwrap().len(),
        1
    );
    assert_eq!(store.list_links(EntityId::from(child.id)).unwrap().len(), 1);

    // Tombstone remove via canonical direction.
    let removed = store
        .remove_link(
            "cli",
            EntityId::from(parent.id),
            EntityId::from(child.id),
            LinkDirection::ParentOf,
        )
        .await
        .unwrap();
    assert!(removed);
    assert!(
        store
            .list_links(EntityId::from(parent.id))
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn doc_refs_fts_and_soft_delete() {
    let (_dir, _db_path, store) = open_test_storage();
    let doc_id = DocumentRefId::generate();

    let saved = store
        .upsert_doc_ref(
            "mcp:antigravity",
            DocumentRef {
                id: doc_id,
                provider: "local_fs".into(),
                uri: "braint/spec.md".into(),
                title: "Architecture Spec".into(),
                mime_type: "text/markdown".into(),
                content_hash: Some("abc123".into()),
                summary: "HLC op-log sync specification".into(),
                updated_hlc: Hlc::ZERO,
                deleted_at: None,
            },
        )
        .await
        .unwrap();
    assert!(saved.updated_hlc > Hlc::ZERO);

    let hits = store
        .list_doc_refs(Some("local_fs"), Some("specification"))
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, doc_id);

    assert_eq!(
        store.resolve_doc_ref_id_prefix(&doc_id.short()).unwrap(),
        doc_id
    );
    let by_uri = store
        .get_doc_ref_by_provider_uri("local_fs", "braint/spec.md")
        .unwrap()
        .expect("found by provider+uri");
    assert_eq!(by_uri.id, doc_id);

    store.delete_doc_ref("cli", doc_id).await.unwrap();
    assert!(store.get_doc_ref(doc_id).unwrap().is_none());
    assert!(
        store
            .get_doc_ref_by_provider_uri("local_fs", "braint/spec.md")
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .list_doc_refs(None, Some("specification"))
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn short_id_prefix_resolution_and_ambiguity() {
    let (_dir, _db_path, store) = open_test_storage();

    let e1 = store
        .create_entry(
            "cli",
            CreateEntryRequest {
                kind: EntryKind::Note,
                title: "First".into(),
                body: "".into(),
                status: None,
                tags: vec![],
            },
        )
        .await
        .unwrap();
    // Full UUID, 8-char short(), and odd-length prefixes resolve unambiguously while unique.
    assert_eq!(store.resolve_id_prefix(&e1.id.to_string()).unwrap(), e1.id);
    assert_eq!(store.resolve_id_prefix(&e1.id.short()).unwrap(), e1.id);
    let odd = &e1.id.0.simple().to_string()[..7];
    assert_eq!(store.resolve_id_prefix(odd).unwrap(), e1.id);

    // Wait 2ms or create a second entry: two same-ms UUIDv7s share the 12-hex timestamp prefix,
    // while a longer 20-hex prefix disambiguates them.
    let e2 = store
        .create_entry(
            "cli",
            CreateEntryRequest {
                kind: EntryKind::Note,
                title: "Second".into(),
                body: "".into(),
                status: None,
                tags: vec![],
            },
        )
        .await
        .unwrap();

    let e2_hex = e2.id.0.simple().to_string();
    assert_eq!(store.resolve_id_prefix(&e2_hex[..21]).unwrap(), e2.id);

    // Invalid hex rejected cleanly.
    assert!(matches!(
        store.resolve_id_prefix("zzzz"),
        Err(StorageError::InvalidPrefix(_))
    ));

    // Shared timestamp prefix triggers AmbiguousPrefix.
    let shared_prefix = &e1.id.0.simple().to_string()[..4];
    if e2_hex.starts_with(shared_prefix) {
        assert!(matches!(
            store.resolve_id_prefix(shared_prefix),
            Err(StorageError::AmbiguousPrefix { .. })
        ));
    }
}

#[tokio::test]
async fn recurring_templates_indexed_query_and_atomic_spawn() {
    let (_dir, _db_path, store) = open_test_storage();

    let tpl = store
        .create_entry(
            "cli",
            CreateEntryRequest {
                kind: EntryKind::Task,
                title: "Take vitamins".into(),
                body: "".into(),
                status: Some(TaskStatus::Open),
                tags: vec![
                    "repeat:daily".into(),
                    "project:health".into(),
                    "scope:always".into(),
                ],
            },
        )
        .await
        .unwrap();

    // An idea tagged repeat:daily must NOT be returned as a recurring task template.
    let _idea = store
        .create_entry(
            "cli",
            CreateEntryRequest {
                kind: EntryKind::Note,
                title: "Not a task".into(),
                body: "".into(),
                status: None,
                tags: vec!["repeat:daily".into()],
            },
        )
        .await
        .unwrap();

    let templates = store.list_recurring_templates().unwrap();
    assert_eq!(templates.len(), 1);
    assert_eq!(templates[0].id, tpl.id);

    let instance_id = EntryId::generate();
    let spawned = store
        .spawn_recurring_instance(tpl.id, "2026-12-16", instance_id)
        .await
        .unwrap();
    assert_eq!(spawned.id, instance_id);
    assert!(spawned.has_tag("when:today"));
    assert!(spawned.has_tag("project:health"));
    assert!(spawned.has_tag("scope:always"));
    assert!(!spawned.has_tag("repeat:daily"));

    assert_eq!(
        store.get_last_spawn_date(tpl.id).unwrap().as_deref(),
        Some("2026-12-16")
    );
    let links = store.list_links(EntityId::from(tpl.id)).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].link_type, LinkType::ParentOf);
    assert_eq!(links[0].to, EntityId::from(instance_id));
}

#[tokio::test]
async fn remote_ops_merge_idempotently_and_reopen_seeds_clock() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("peer.db");
    let local_dev = DeviceId::generate();
    let remote_dev = DeviceId::generate();

    let entry_id = EntryId::generate();
    let entity_id = EntityId::from(entry_id);

    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;

    let op1 = SyncOp {
        op_id: SyncOpId::generate(),
        device_id: remote_dev,
        hlc: Hlc::pack(now_ms + 100, 1),
        entity_type: SyncEntityType::Entry,
        entity_id,
        kind: SyncOpKind::CreateEntry {
            kind: EntryKind::Task,
            title: "Remote task".into(),
            body: "".into(),
            status: Some(TaskStatus::Open),
        },
    };
    let op2 = SyncOp {
        op_id: SyncOpId::generate(),
        device_id: remote_dev,
        hlc: Hlc::pack(now_ms + 100, 2),
        entity_type: SyncEntityType::Tag,
        entity_id,
        kind: SyncOpKind::AddTag {
            tag: "project:homelab".into(),
        },
    };

    {
        let store = StorageHandle::open(&db_path, local_dev).unwrap();
        let applied = store
            .apply_remote_ops(vec![op1.clone(), op2.clone()])
            .await
            .unwrap();
        assert_eq!(applied, 2);

        // Re-applying identical ops is a no-op.
        let dup_applied = store
            .apply_remote_ops(vec![op1.clone(), op2])
            .await
            .unwrap();
        assert_eq!(dup_applied, 0);

        let entry = store.get_entry(entry_id).unwrap().unwrap();
        assert_eq!(entry.title, "Remote task");
        assert_eq!(entry.projects(), vec!["homelab"]);

        let wm = store.get_watermark().unwrap();
        assert_eq!(wm.get(&remote_dev), Hlc::pack(now_ms + 100, 2));
        assert!(store.clock().current() > Hlc::pack(now_ms + 100, 2));
    }

    // Reopening seeds HlcClock from persisted max(hlc).
    let reopened = StorageHandle::open(&db_path, local_dev).unwrap();
    assert!(reopened.clock().current() >= Hlc::pack(now_ms + 100, 2));
}

#[tokio::test]
async fn sync_peers_persistence_and_ops_watch_notification() {
    let (_dir, _db_path, store) = open_test_storage();
    let mut rx = store.subscribe_ops();
    let initial_seq = *rx.borrow();

    let _entry = store
        .create_entry(
            "cli",
            CreateEntryRequest {
                kind: EntryKind::Task,
                title: "Test watch bump".into(),
                body: String::new(),
                status: Some(TaskStatus::Open),
                tags: vec![],
            },
        )
        .await
        .unwrap();

    rx.changed().await.unwrap();
    assert!(*rx.borrow() > initial_seq);

    let peer_dev = DeviceId::generate();
    let rec = braint_proto::SyncPeerRecord {
        device_id: peer_dev,
        name: "homelab".into(),
        endpoint_url: Some("http://127.0.0.1:7433".into()),
        last_pulled_hlc: Hlc::pack(500, 1),
        last_seen_ms: Some(1_700_000_000_000),
    };
    store.upsert_sync_peer(rec.clone()).await.unwrap();
    let peers = store.list_sync_peers().unwrap();
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0], rec);
}
