//! Async `StorageHandle` backed by a dedicated OS writer thread and WAL read pool.

use crate::error::{Result, StorageError};
use crate::migrations;
use crate::ops::{self, ApplyOpsOutcome};
use crate::pool::ReadPool;
use crate::queries;
use braint_core::HlcClock;
use braint_proto::{
    ActivityRecord, CreateEntryRequest, DeviceId, DocumentRef, DocumentRefId, EntityId, Entry,
    EntryId, EntryLink, Hlc, LinkDirection, SearchQuery, SyncOp, SyncPeerRecord, TagPatchRequest,
    UpdateEntryRequest, VectorWatermark,
};
use rusqlite::Connection;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot, watch};

enum WriteCommand {
    CreateEntry {
        actor: String,
        req: CreateEntryRequest,
        reply: oneshot::Sender<Result<Entry>>,
    },
    UpdateEntry {
        actor: String,
        id: EntryId,
        patch: UpdateEntryRequest,
        reply: oneshot::Sender<Result<Entry>>,
    },
    PatchTags {
        actor: String,
        id: EntryId,
        patch: TagPatchRequest,
        reply: oneshot::Sender<Result<Entry>>,
    },
    DeleteEntry {
        actor: String,
        id: EntryId,
        reply: oneshot::Sender<Result<Hlc>>,
    },
    AddLink {
        actor: String,
        from: EntityId,
        to: EntityId,
        direction: LinkDirection,
        reply: oneshot::Sender<Result<EntryLink>>,
    },
    RemoveLink {
        actor: String,
        from: EntityId,
        to: EntityId,
        direction: LinkDirection,
        reply: oneshot::Sender<Result<bool>>,
    },
    UpsertDocRef {
        actor: String,
        doc: DocumentRef,
        reply: oneshot::Sender<Result<DocumentRef>>,
    },
    DeleteDocRef {
        actor: String,
        id: DocumentRefId,
        reply: oneshot::Sender<Result<Hlc>>,
    },
    UpsertSchedulerState {
        template_id: EntryId,
        date_str: String,
        reply: oneshot::Sender<Result<()>>,
    },
    SpawnRecurringInstance {
        template_id: EntryId,
        spawn_date: String,
        instance_id: EntryId,
        reply: oneshot::Sender<Result<Entry>>,
    },
    ApplyRemoteOps {
        ops: Vec<SyncOp>,
        reply: oneshot::Sender<Result<ApplyOpsOutcome>>,
    },
    UpsertSyncPeer {
        peer: SyncPeerRecord,
        reply: oneshot::Sender<Result<()>>,
    },
}

/// Cloneable async handle to `braint`'s SQLite WAL database.
///
/// Writes execute sequentially on one dedicated OS writer thread (`mpsc` + `oneshot`);
/// reads run concurrently against a WAL read-only connection pool.
#[derive(Clone)]
pub struct StorageHandle {
    write_tx: mpsc::Sender<WriteCommand>,
    read_pool: Arc<ReadPool>,
    clock: Arc<HlcClock>,
    ops_seq_rx: watch::Receiver<u64>,
}

impl StorageHandle {
    /// Open or create the SQLite database at `path`, run migrations, seed [`HlcClock`],
    /// and spawn the dedicated writer actor thread.
    pub fn open(path: &Path, device_id: DeviceId) -> Result<Self> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }

        let mut conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )?;
        migrations::run(&mut conn)?;

        let initial_hlc = queries::max_hlc(&conn)?;
        let clock = Arc::new(HlcClock::with_initial(device_id, initial_hlc));
        let read_pool = Arc::new(ReadPool::new(path.to_path_buf(), 8));

        let (write_tx, mut write_rx) = mpsc::channel::<WriteCommand>(256);
        let (ops_seq_tx, ops_seq_rx) = watch::channel::<u64>(0);
        let writer_clock = Arc::clone(&clock);

        std::thread::Builder::new()
            .name("braint-sqlite-writer".to_string())
            .spawn(move || {
                let mut seq: u64 = 0;
                let mut bump_ops = || {
                    seq = seq.wrapping_add(1);
                    let _ = ops_seq_tx.send(seq);
                };

                while let Some(cmd) = write_rx.blocking_recv() {
                    match cmd {
                        WriteCommand::CreateEntry { actor, req, reply } => {
                            let res = ops::create_entry(&mut conn, &writer_clock, &actor, req);
                            if res.is_ok() {
                                bump_ops();
                            }
                            let _ = reply.send(res);
                        }
                        WriteCommand::UpdateEntry {
                            actor,
                            id,
                            patch,
                            reply,
                        } => {
                            let res =
                                ops::update_entry(&mut conn, &writer_clock, &actor, id, patch);
                            if res.is_ok() {
                                bump_ops();
                            }
                            let _ = reply.send(res);
                        }
                        WriteCommand::PatchTags {
                            actor,
                            id,
                            patch,
                            reply,
                        } => {
                            let res = ops::patch_tags(&mut conn, &writer_clock, &actor, id, patch);
                            if res.is_ok() {
                                bump_ops();
                            }
                            let _ = reply.send(res);
                        }
                        WriteCommand::DeleteEntry { actor, id, reply } => {
                            let res = ops::delete_entry(&mut conn, &writer_clock, &actor, id);
                            if res.is_ok() {
                                bump_ops();
                            }
                            let _ = reply.send(res);
                        }
                        WriteCommand::AddLink {
                            actor,
                            from,
                            to,
                            direction,
                            reply,
                        } => {
                            let res = ops::add_link(
                                &mut conn,
                                &writer_clock,
                                &actor,
                                from,
                                to,
                                direction,
                            );
                            if res.is_ok() {
                                bump_ops();
                            }
                            let _ = reply.send(res);
                        }
                        WriteCommand::RemoveLink {
                            actor,
                            from,
                            to,
                            direction,
                            reply,
                        } => {
                            let res = ops::remove_link(
                                &mut conn,
                                &writer_clock,
                                &actor,
                                from,
                                to,
                                direction,
                            );
                            if matches!(res, Ok(true)) {
                                bump_ops();
                            }
                            let _ = reply.send(res);
                        }
                        WriteCommand::UpsertDocRef { actor, doc, reply } => {
                            let res = ops::upsert_doc_ref(&mut conn, &writer_clock, &actor, doc);
                            if res.is_ok() {
                                bump_ops();
                            }
                            let _ = reply.send(res);
                        }
                        WriteCommand::DeleteDocRef { actor, id, reply } => {
                            let res = ops::delete_doc_ref(&mut conn, &writer_clock, &actor, id);
                            if res.is_ok() {
                                bump_ops();
                            }
                            let _ = reply.send(res);
                        }
                        WriteCommand::UpsertSchedulerState {
                            template_id,
                            date_str,
                            reply,
                        } => {
                            let _ = reply.send(ops::upsert_scheduler_state(
                                &mut conn,
                                template_id,
                                &date_str,
                            ));
                        }
                        WriteCommand::SpawnRecurringInstance {
                            template_id,
                            spawn_date,
                            instance_id,
                            reply,
                        } => {
                            let res = ops::spawn_recurring_instance(
                                &mut conn,
                                &writer_clock,
                                template_id,
                                &spawn_date,
                                instance_id,
                            );
                            if res.is_ok() {
                                bump_ops();
                            }
                            let _ = reply.send(res);
                        }
                        WriteCommand::ApplyRemoteOps { ops: batch, reply } => {
                            let res =
                                ops::apply_remote_ops_detailed(&mut conn, &writer_clock, batch);
                            if let Ok(ref out) = res
                                && out.applied > 0
                            {
                                bump_ops();
                            }
                            let _ = reply.send(res);
                        }
                        WriteCommand::UpsertSyncPeer { peer, reply } => {
                            let _ = reply.send(ops::upsert_sync_peer(&mut conn, &peer));
                        }
                    }
                }
            })?;

        Ok(Self {
            write_tx,
            read_pool,
            clock,
            ops_seq_rx,
        })
    }

    /// Access the shared [`HlcClock`].
    pub fn clock(&self) -> &Arc<HlcClock> {
        &self.clock
    }

    /// Return the local peer's [`DeviceId`].
    pub fn device_id(&self) -> DeviceId {
        self.clock.device_id()
    }

    /// Subscribe to monotonically increasing op-log sequence ticks emitted on every committed op.
    pub fn subscribe_ops(&self) -> watch::Receiver<u64> {
        self.ops_seq_rx.clone()
    }

    async fn send_write<T>(
        &self,
        build: impl FnOnce(oneshot::Sender<Result<T>>) -> WriteCommand,
    ) -> Result<T> {
        let (tx, rx) = oneshot::channel();
        self.write_tx
            .send(build(tx))
            .await
            .map_err(|_| StorageError::ChannelClosed)?;
        rx.await.map_err(|_| StorageError::ChannelClosed)?
    }

    pub async fn create_entry(&self, actor: &str, req: CreateEntryRequest) -> Result<Entry> {
        let actor = actor.to_string();
        self.send_write(|reply| WriteCommand::CreateEntry { actor, req, reply })
            .await
    }

    pub async fn update_entry(
        &self,
        actor: &str,
        id: EntryId,
        patch: UpdateEntryRequest,
    ) -> Result<Entry> {
        let actor = actor.to_string();
        self.send_write(|reply| WriteCommand::UpdateEntry {
            actor,
            id,
            patch,
            reply,
        })
        .await
    }

    pub async fn patch_tags(
        &self,
        actor: &str,
        id: EntryId,
        patch: TagPatchRequest,
    ) -> Result<Entry> {
        let actor = actor.to_string();
        self.send_write(|reply| WriteCommand::PatchTags {
            actor,
            id,
            patch,
            reply,
        })
        .await
    }

    pub async fn delete_entry(&self, actor: &str, id: EntryId) -> Result<Hlc> {
        let actor = actor.to_string();
        self.send_write(|reply| WriteCommand::DeleteEntry { actor, id, reply })
            .await
    }

    pub async fn add_link(
        &self,
        actor: &str,
        from: EntityId,
        to: EntityId,
        direction: LinkDirection,
    ) -> Result<EntryLink> {
        let actor = actor.to_string();
        self.send_write(|reply| WriteCommand::AddLink {
            actor,
            from,
            to,
            direction,
            reply,
        })
        .await
    }

    pub async fn remove_link(
        &self,
        actor: &str,
        from: EntityId,
        to: EntityId,
        direction: LinkDirection,
    ) -> Result<bool> {
        let actor = actor.to_string();
        self.send_write(|reply| WriteCommand::RemoveLink {
            actor,
            from,
            to,
            direction,
            reply,
        })
        .await
    }

    pub async fn upsert_doc_ref(&self, actor: &str, doc: DocumentRef) -> Result<DocumentRef> {
        let actor = actor.to_string();
        self.send_write(|reply| WriteCommand::UpsertDocRef { actor, doc, reply })
            .await
    }

    pub async fn delete_doc_ref(&self, actor: &str, id: DocumentRefId) -> Result<Hlc> {
        let actor = actor.to_string();
        self.send_write(|reply| WriteCommand::DeleteDocRef { actor, id, reply })
            .await
    }

    pub async fn upsert_scheduler_state(&self, template_id: EntryId, date_str: &str) -> Result<()> {
        let date_str = date_str.to_string();
        self.send_write(|reply| WriteCommand::UpsertSchedulerState {
            template_id,
            date_str,
            reply,
        })
        .await
    }

    pub async fn spawn_recurring_instance(
        &self,
        template_id: EntryId,
        spawn_date: &str,
        instance_id: EntryId,
    ) -> Result<Entry> {
        let spawn_date = spawn_date.to_string();
        self.send_write(|reply| WriteCommand::SpawnRecurringInstance {
            template_id,
            spawn_date,
            instance_id,
            reply,
        })
        .await
    }

    pub async fn apply_remote_ops(&self, ops: Vec<SyncOp>) -> Result<usize> {
        Ok(self.apply_remote_ops_detailed(ops).await?.applied)
    }

    pub async fn apply_remote_ops_detailed(&self, ops: Vec<SyncOp>) -> Result<ApplyOpsOutcome> {
        self.send_write(|reply| WriteCommand::ApplyRemoteOps { ops, reply })
            .await
    }

    pub async fn upsert_sync_peer(&self, peer: SyncPeerRecord) -> Result<()> {
        self.send_write(|reply| WriteCommand::UpsertSyncPeer { peer, reply })
            .await
    }

    pub fn get_entry(&self, id: EntryId) -> Result<Option<Entry>> {
        let conn = self.read_pool.get()?;
        queries::get_entry(&conn, id)
    }

    pub fn resolve_id_prefix(&self, prefix: &str) -> Result<EntryId> {
        let conn = self.read_pool.get()?;
        queries::resolve_id_prefix(&conn, prefix)
    }

    pub fn list_entries(&self, query: &SearchQuery) -> Result<Vec<Entry>> {
        let conn = self.read_pool.get()?;
        queries::list_entries(&conn, query)
    }

    pub fn list_recurring_templates(&self) -> Result<Vec<Entry>> {
        let conn = self.read_pool.get()?;
        queries::list_recurring_templates(&conn)
    }

    pub fn list_links(&self, entity_id: EntityId) -> Result<Vec<EntryLink>> {
        let conn = self.read_pool.get()?;
        queries::list_links(&conn, entity_id)
    }

    pub fn get_doc_ref(&self, id: DocumentRefId) -> Result<Option<DocumentRef>> {
        let conn = self.read_pool.get()?;
        queries::get_doc_ref(&conn, id)
    }

    pub fn get_doc_ref_by_provider_uri(
        &self,
        provider: &str,
        uri: &str,
    ) -> Result<Option<DocumentRef>> {
        let conn = self.read_pool.get()?;
        queries::get_doc_ref_by_provider_uri(&conn, provider, uri)
    }

    pub fn resolve_doc_ref_id_prefix(&self, prefix: &str) -> Result<DocumentRefId> {
        let conn = self.read_pool.get()?;
        queries::resolve_doc_ref_id_prefix(&conn, prefix)
    }

    pub fn list_doc_refs(
        &self,
        provider: Option<&str>,
        q: Option<&str>,
    ) -> Result<Vec<DocumentRef>> {
        let conn = self.read_pool.get()?;
        queries::list_doc_refs(&conn, provider, q)
    }

    pub fn list_activity(
        &self,
        limit: usize,
        before_seq: Option<i64>,
    ) -> Result<Vec<ActivityRecord>> {
        let conn = self.read_pool.get()?;
        queries::list_activity(&conn, limit, before_seq)
    }

    pub fn get_last_spawn_date(&self, template_id: EntryId) -> Result<Option<String>> {
        let conn = self.read_pool.get()?;
        queries::get_last_spawn_date(&conn, template_id)
    }

    pub fn get_watermark(&self) -> Result<VectorWatermark> {
        let conn = self.read_pool.get()?;
        queries::get_watermark(&conn)
    }

    pub fn list_ops_since(
        &self,
        watermark: &VectorWatermark,
        limit: Option<usize>,
    ) -> Result<Vec<SyncOp>> {
        let conn = self.read_pool.get()?;
        queries::list_ops_since(&conn, watermark, limit)
    }

    pub fn list_sync_peers(&self) -> Result<Vec<SyncPeerRecord>> {
        let conn = self.read_pool.get()?;
        queries::list_sync_peers(&conn)
    }
}
