//! Deterministic multi-peer P2P sync simulation tests over `StorageHandle` + `SyncTransport`.

use async_trait::async_trait;
use braint_proto::{
    CreateEntryRequest, DeviceId, DocumentRef, DocumentRefId, EntityId, EntryKind, Hlc,
    LinkDirection, SearchQuery, SyncExchangeRequest, SyncExchangeResponse, TagPatchRequest,
    TaskStatus, UpdateEntryRequest, VectorWatermark,
};
use braint_storage::StorageHandle;
use braint_sync::error::{Result, SyncError};
use braint_sync::protocol::{DEFAULT_MAX_BATCH_OPS, handle_exchange, sync_once_with_transport};
use braint_sync::transport::SyncTransport;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

struct SimPeer {
    _dir: TempDir,
    store: StorageHandle,
    online: Arc<Mutex<bool>>,
    remote_watermarks: BTreeMap<DeviceId, VectorWatermark>,
}

impl SimPeer {
    fn new(dev_id: DeviceId) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("braint.db");
        let store = StorageHandle::open(&db, dev_id).unwrap();
        Self {
            _dir: dir,
            store,
            online: Arc::new(Mutex::new(true)),
            remote_watermarks: BTreeMap::new(),
        }
    }

    fn set_online(&self, on: bool) {
        *self.online.lock().unwrap() = on;
    }

    fn transport_to(&self, target: &SimPeer) -> DirectPeerTransport {
        DirectPeerTransport {
            target: target.store.clone(),
            source_online: Arc::clone(&self.online),
            target_online: Arc::clone(&target.online),
        }
    }

    async fn sync_with(&mut self, target: &SimPeer) -> Result<(usize, usize)> {
        let transport = self.transport_to(target);
        let mut wm = self
            .remote_watermarks
            .entry(target.store.device_id())
            .or_default()
            .clone();
        let summary =
            sync_once_with_transport(&self.store, &transport, &mut wm, DEFAULT_MAX_BATCH_OPS)
                .await?;
        self.remote_watermarks.insert(target.store.device_id(), wm);
        Ok((summary.pushed, summary.pulled))
    }

    fn snapshot_all_entries(&self) -> Vec<EntrySnapshot> {
        let mut list: Vec<EntrySnapshot> = self
            .store
            .list_entries(&SearchQuery::default())
            .unwrap()
            .into_iter()
            .map(|e| (e.id.0, e.kind, e.title, e.body, e.status, e.tags))
            .collect();
        list.sort_by_key(|t| t.0);
        list
    }
}

type EntrySnapshot = (
    uuid::Uuid,
    EntryKind,
    String,
    String,
    Option<TaskStatus>,
    Vec<String>,
);

struct DirectPeerTransport {
    target: StorageHandle,
    source_online: Arc<Mutex<bool>>,
    target_online: Arc<Mutex<bool>>,
}

#[async_trait]
impl SyncTransport for DirectPeerTransport {
    async fn exchange(&self, req: SyncExchangeRequest) -> Result<SyncExchangeResponse> {
        if !*self.source_online.lock().unwrap() || !*self.target_online.lock().unwrap() {
            return Err(SyncError::Protocol("peer offline".to_string()));
        }
        let (resp, _) = handle_exchange(&self.target, req, DEFAULT_MAX_BATCH_OPS).await?;
        Ok(resp)
    }
}

#[tokio::test]
async fn concurrent_offline_field_edits_lww_converge() {
    let dev_a = DeviceId(uuid::Uuid::from_u128(1));
    let dev_b = DeviceId(uuid::Uuid::from_u128(2));
    let mut peer_a = SimPeer::new(dev_a);
    let mut peer_b = SimPeer::new(dev_b);

    // Seed shared task on Peer A and sync to Peer B.
    let task = peer_a
        .store
        .create_entry(
            "cli",
            CreateEntryRequest {
                kind: EntryKind::Task,
                title: "Initial title".into(),
                body: "Initial body".into(),
                status: Some(TaskStatus::Open),
                tags: vec!["project:braint".into()],
            },
        )
        .await
        .unwrap();
    peer_a.sync_with(&peer_b).await.unwrap();

    // Both go offline: A edits title; B edits body & status + later same-field tie-break on B.
    peer_a
        .store
        .update_entry(
            "cli",
            task.id,
            UpdateEntryRequest {
                title: Some("Edited title from A".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();

    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    peer_b
        .store
        .update_entry(
            "cli",
            task.id,
            UpdateEntryRequest {
                body: Some("Detailed body from B".into()),
                status: Some(Some(TaskStatus::Doing)),
                ..Default::default()
            },
        )
        .await
        .unwrap();

    // Sync in both directions — disjoint fields both survive!
    peer_a.sync_with(&peer_b).await.unwrap();
    peer_b.sync_with(&peer_a).await.unwrap();

    let on_a = peer_a.store.get_entry(task.id).unwrap().unwrap();
    let on_b = peer_b.store.get_entry(task.id).unwrap().unwrap();
    assert_eq!(on_a.title, "Edited title from A");
    assert_eq!(on_a.body, "Detailed body from B");
    assert_eq!(on_a.status, Some(TaskStatus::Doing));
    assert_eq!(peer_a.snapshot_all_entries(), peer_b.snapshot_all_entries());
    assert_eq!(on_a.title, on_b.title);
}

#[tokio::test]
async fn concurrent_offline_tag_adds_and_removes_add_wins_converge() {
    let mut peer_a = SimPeer::new(DeviceId(uuid::Uuid::from_u128(10)));
    let mut peer_b = SimPeer::new(DeviceId(uuid::Uuid::from_u128(20)));

    let entry = peer_a
        .store
        .create_entry(
            "cli",
            CreateEntryRequest {
                kind: EntryKind::Note,
                title: "Shared note".into(),
                body: String::new(),
                status: None,
                tags: vec!["#wip".into()],
            },
        )
        .await
        .unwrap();
    peer_a.sync_with(&peer_b).await.unwrap();

    // Peer A removes #wip and adds #ready; Peer B removes/re-adds #wip later and adds #reviewed.
    peer_a
        .store
        .patch_tags(
            "cli",
            entry.id,
            TagPatchRequest {
                add: vec!["#ready".into()],
                remove: vec!["#wip".into()],
            },
        )
        .await
        .unwrap();

    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    peer_b
        .store
        .patch_tags(
            "cli",
            entry.id,
            TagPatchRequest {
                add: vec!["#wip".into(), "#reviewed".into()],
                remove: vec![],
            },
        )
        .await
        .unwrap();

    peer_a.sync_with(&peer_b).await.unwrap();
    peer_b.sync_with(&peer_a).await.unwrap();

    let on_a = peer_a.store.get_entry(entry.id).unwrap().unwrap();
    let on_b = peer_b.store.get_entry(entry.id).unwrap().unwrap();
    assert_eq!(on_a.tags, vec!["#ready", "#reviewed", "#wip"]);
    assert_eq!(on_a.tags, on_b.tags);
}

#[tokio::test]
async fn offline_delete_vs_edit_tombstone_converges() {
    let mut peer_a = SimPeer::new(DeviceId(uuid::Uuid::from_u128(30)));
    let mut peer_b = SimPeer::new(DeviceId(uuid::Uuid::from_u128(40)));

    let entry = peer_a
        .store
        .create_entry(
            "cli",
            CreateEntryRequest {
                kind: EntryKind::Task,
                title: "Ephemeral task".into(),
                body: String::new(),
                status: Some(TaskStatus::Open),
                tags: vec![],
            },
        )
        .await
        .unwrap();
    peer_a.sync_with(&peer_b).await.unwrap();

    // Peer A deletes offline while Peer B edits offline later.
    peer_a.store.delete_entry("cli", entry.id).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    peer_b
        .store
        .update_entry(
            "cli",
            entry.id,
            UpdateEntryRequest {
                title: Some("Edited while deleted elsewhere".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();

    peer_a.sync_with(&peer_b).await.unwrap();
    peer_b.sync_with(&peer_a).await.unwrap();

    // Tombstone wins everywhere & FTS index is cleaned on both peers.
    assert!(peer_a.store.get_entry(entry.id).unwrap().is_none());
    assert!(peer_b.store.get_entry(entry.id).unwrap().is_none());
    let fts_b = peer_b
        .store
        .list_entries(&SearchQuery {
            q: Some("Edited".into()),
            ..Default::default()
        })
        .unwrap();
    assert!(fts_b.is_empty());
}

#[tokio::test]
async fn transitive_sync_mobile_laptop_homelab_while_homelab_down() {
    let laptop = SimPeer::new(DeviceId(uuid::Uuid::from_u128(100)));
    let mut homelab = SimPeer::new(DeviceId(uuid::Uuid::from_u128(200)));
    let mut mobile = SimPeer::new(DeviceId(uuid::Uuid::from_u128(300)));

    // 1. Homelab goes offline.
    homelab.set_online(false);
    assert!(mobile.sync_with(&homelab).await.is_err());

    // 2. Mobile and Laptop create distinct tasks offline.
    let mobile_task = mobile
        .store
        .create_entry(
            "app",
            CreateEntryRequest {
                kind: EntryKind::Task,
                title: "Benchmark MinIO vs Garage on ARM".into(),
                body: String::new(),
                status: Some(TaskStatus::Open),
                tags: vec!["project:homelab".into(), "#research".into()],
            },
        )
        .await
        .unwrap();

    let laptop_task = laptop
        .store
        .create_entry(
            "cli",
            CreateEntryRequest {
                kind: EntryKind::Task,
                title: "Review phase 5 sync".into(),
                body: String::new(),
                status: Some(TaskStatus::Open),
                tags: vec!["project:braint".into()],
            },
        )
        .await
        .unwrap();

    // 3. Mobile syncs directly with Laptop while Homelab is unreachable.
    mobile.sync_with(&laptop).await.unwrap();
    assert_eq!(laptop.snapshot_all_entries(), mobile.snapshot_all_entries());
    assert!(laptop.store.get_entry(mobile_task.id).unwrap().is_some());

    // 4. Mobile now goes offline; Homelab comes back online and syncs ONLY with Laptop.
    mobile.set_online(false);
    homelab.set_online(true);
    homelab.sync_with(&laptop).await.unwrap();

    // 5. Homelab has BOTH Mobile's task and Laptop's task transitively!
    assert_eq!(
        homelab.snapshot_all_entries(),
        laptop.snapshot_all_entries()
    );
    assert_eq!(
        homelab.snapshot_all_entries(),
        mobile.snapshot_all_entries()
    );
    assert!(homelab.store.get_entry(mobile_task.id).unwrap().is_some());
    assert!(homelab.store.get_entry(laptop_task.id).unwrap().is_some());

    // Verify zero redundant ops on repeat sync.
    let (pushed, pulled) = homelab.sync_with(&laptop).await.unwrap();
    assert_eq!(pushed, 0);
    assert_eq!(pulled, 0);
}

#[tokio::test]
async fn doc_refs_links_and_paginated_batch_exchange_converge() {
    let peer_a = SimPeer::new(DeviceId(uuid::Uuid::from_u128(501)));
    let peer_b = SimPeer::new(DeviceId(uuid::Uuid::from_u128(502)));

    let t1 = peer_a
        .store
        .create_entry(
            "cli",
            CreateEntryRequest {
                kind: EntryKind::Task,
                title: "Spec task".into(),
                body: String::new(),
                status: Some(TaskStatus::Open),
                tags: vec!["project:braint".into()],
            },
        )
        .await
        .unwrap();

    let doc_id = DocumentRefId::generate();
    let doc = DocumentRef {
        id: doc_id,
        provider: "s3".into(),
        uri: "braint/architecture.md".into(),
        title: "architecture.md".into(),
        mime_type: "text/markdown".into(),
        content_hash: Some("abc123".into()),
        summary: "System architecture".into(),
        updated_hlc: Hlc::ZERO,
        deleted_at: None,
    };
    peer_a.store.upsert_doc_ref("cli", doc).await.unwrap();
    peer_a
        .store
        .add_link(
            "cli",
            EntityId::from(doc_id),
            EntityId::from(t1.id),
            LinkDirection::RelatesTo,
        )
        .await
        .unwrap();

    // Sync with tiny max_batch = 1 to exercise multi-round pagination.
    let transport = peer_a.transport_to(&peer_b);
    let mut wm = VectorWatermark::default();
    let summary = sync_once_with_transport(&peer_a.store, &transport, &mut wm, 1)
        .await
        .unwrap();
    assert_eq!(summary.pushed, 4); // CreateEntry + AddTag + UpsertDocRef + AddLink

    assert!(peer_b.store.get_doc_ref(doc_id).unwrap().is_some());
    assert_eq!(
        peer_b
            .store
            .list_links(EntityId::from(doc_id))
            .unwrap()
            .len(),
        1
    );
}
