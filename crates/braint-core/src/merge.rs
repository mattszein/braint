//! Pure CRDT merge engine (`braint-core::merge`).
//!
//! Deterministic convergence across offline peers:
//! - Scalar entry fields (`kind`, `title`, `body`, `status`): LWW by `HlcStamp { hlc, device }`.
//! - Tags and links: Add-Wins Observed-Remove Set (`added_hlc` vs `removed_hlc`).
//! - Deletes: Soft-delete tombstones (`deleted_hlc`).
//! - Operations are idempotent by `SyncOpId`.

use crate::error::{CoreError, Result};
use braint_proto::{
    DeviceId, DocumentRef, DocumentRefId, EntityId, Entry, EntryId, EntryKind, EntryLink,
    FieldHlcs, Hlc, HlcStamp, LinkType, SyncOp, SyncOpId, SyncOpKind, TaskStatus,
};
use std::collections::{BTreeMap, HashSet};

/// In-memory materialized state for a single entry row plus per-field LWW clocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryState {
    pub id: EntryId,
    pub kind: EntryKind,
    pub title: String,
    pub body: String,
    pub status: Option<TaskStatus>,
    pub created_hlc: Hlc,
    pub updated_hlc: Hlc,
    pub deleted_hlc: Option<Hlc>,
    pub field_hlcs: FieldHlcs,
}

impl EntryState {
    /// Convert this materialized state + active tags into a wire [`Entry`].
    pub fn to_entry(&self, tags: Vec<String>) -> Entry {
        Entry {
            id: self.id,
            kind: self.kind,
            title: self.title.clone(),
            body: self.body.clone(),
            status: self.status,
            created_hlc: self.created_hlc,
            updated_hlc: self.updated_hlc,
            deleted_at: self.deleted_hlc,
            tags,
        }
    }
}

/// Add-Wins Observed-Remove state for one `(entry_id, tag)` edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TagState {
    pub added_hlc: Hlc,
    pub removed_hlc: Option<Hlc>,
}

impl TagState {
    /// Active iff `removed_hlc` is `None` (cleared whenever an add wins).
    pub const fn is_active(&self) -> bool {
        self.removed_hlc.is_none()
    }
}

/// Add-Wins Observed-Remove state for one canonical `(from_id, to_id, link_type)` edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkState {
    pub added_hlc: Hlc,
    pub removed_hlc: Option<Hlc>,
}

impl LinkState {
    /// Active iff `removed_hlc` is `None`.
    pub const fn is_active(&self) -> bool {
        self.removed_hlc.is_none()
    }
}

/// Materialized state for a [`DocumentRef`] plus last-writer device for LWW tie-breaking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocRefState {
    pub doc: DocumentRef,
    pub updated_device: DeviceId,
}

/// Pure in-memory CRDT database state for deterministic sync simulation & testing.
#[derive(Debug, Clone, Default)]
pub struct MergeState {
    pub entries: BTreeMap<EntryId, EntryState>,
    pub tags: BTreeMap<(EntryId, String), TagState>,
    pub links: BTreeMap<(EntityId, EntityId, LinkType), LinkState>,
    pub doc_refs: BTreeMap<DocumentRefId, DocRefState>,
    pub applied_ops: HashSet<SyncOpId>,
}

impl MergeState {
    /// Collect active, sorted tags for `entry_id`.
    pub fn active_tags(&self, entry_id: EntryId) -> Vec<String> {
        self.tags
            .iter()
            .filter(|((eid, _), state)| *eid == entry_id && state.is_active())
            .map(|((_, tag), _)| tag.clone())
            .collect()
    }

    /// Materialize an active [`Entry`] by ID, or `None` if missing or deleted.
    pub fn get_entry(&self, entry_id: EntryId) -> Option<Entry> {
        let st = self.entries.get(&entry_id)?;
        if st.deleted_hlc.is_some() {
            return None;
        }
        Some(st.to_entry(self.active_tags(entry_id)))
    }

    /// Materialize all active links involving `entity_id`.
    pub fn active_links_for(&self, entity_id: EntityId) -> Vec<EntryLink> {
        self.links
            .iter()
            .filter(|((from, to, _), st)| {
                st.is_active() && (*from == entity_id || *to == entity_id)
            })
            .map(|((from, to, link_type), st)| EntryLink {
                from: *from,
                to: *to,
                link_type: *link_type,
                added_hlc: st.added_hlc,
                removed_hlc: st.removed_hlc,
            })
            .collect()
    }
}

fn should_win_field(field_hlcs: &FieldHlcs, field: &str, incoming: HlcStamp) -> bool {
    match field_hlcs.get(field) {
        Some(&existing) => incoming > existing,
        None => true,
    }
}

fn set_field_stamp(field_hlcs: &mut FieldHlcs, field: &str, stamp: HlcStamp) {
    field_hlcs.insert(field.to_string(), stamp);
}

/// Merge a single entry-targeted [`SyncOp`] (`CreateEntry`, `UpdateEntry`, or `DeleteEntry`).
pub fn merge_entry_op(current: Option<EntryState>, op: &SyncOp) -> Result<Option<EntryState>> {
    let entry_id = op.entity_id.as_entry_id();
    let incoming_stamp = HlcStamp {
        hlc: op.hlc,
        device: op.device_id,
    };

    match &op.kind {
        SyncOpKind::CreateEntry {
            kind,
            title,
            body,
            status,
        } => {
            let mut st = current.unwrap_or_else(|| EntryState {
                id: entry_id,
                kind: *kind,
                title: title.clone(),
                body: body.clone(),
                status: *status,
                created_hlc: op.hlc,
                updated_hlc: op.hlc,
                deleted_hlc: None,
                field_hlcs: FieldHlcs::new(),
            });

            if op.hlc < st.created_hlc || st.created_hlc == Hlc::ZERO {
                st.created_hlc = op.hlc;
            }
            if op.hlc > st.updated_hlc {
                st.updated_hlc = op.hlc;
            }
            if should_win_field(&st.field_hlcs, "kind", incoming_stamp) {
                st.kind = *kind;
                set_field_stamp(&mut st.field_hlcs, "kind", incoming_stamp);
            }
            if should_win_field(&st.field_hlcs, "title", incoming_stamp) {
                st.title = title.clone();
                set_field_stamp(&mut st.field_hlcs, "title", incoming_stamp);
            }
            if should_win_field(&st.field_hlcs, "body", incoming_stamp) {
                st.body = body.clone();
                set_field_stamp(&mut st.field_hlcs, "body", incoming_stamp);
            }
            if should_win_field(&st.field_hlcs, "status", incoming_stamp) {
                st.status = *status;
                set_field_stamp(&mut st.field_hlcs, "status", incoming_stamp);
            }
            Ok(Some(st))
        }

        SyncOpKind::UpdateEntry {
            kind,
            title,
            body,
            status,
        } => {
            let mut st = current.unwrap_or_else(|| EntryState {
                id: entry_id,
                kind: kind.unwrap_or(EntryKind::Idea),
                title: title.clone().unwrap_or_default(),
                body: body.clone().unwrap_or_default(),
                status: status.flatten(),
                created_hlc: op.hlc,
                updated_hlc: op.hlc,
                deleted_hlc: None,
                field_hlcs: FieldHlcs::new(),
            });

            if op.hlc > st.updated_hlc {
                st.updated_hlc = op.hlc;
            }
            if let Some(new_kind) = kind
                && should_win_field(&st.field_hlcs, "kind", incoming_stamp)
            {
                st.kind = *new_kind;
                set_field_stamp(&mut st.field_hlcs, "kind", incoming_stamp);
            }
            if let Some(new_title) = title
                && should_win_field(&st.field_hlcs, "title", incoming_stamp)
            {
                st.title = new_title.clone();
                set_field_stamp(&mut st.field_hlcs, "title", incoming_stamp);
            }
            if let Some(new_body) = body
                && should_win_field(&st.field_hlcs, "body", incoming_stamp)
            {
                st.body = new_body.clone();
                set_field_stamp(&mut st.field_hlcs, "body", incoming_stamp);
            }
            if let Some(new_status) = status
                && should_win_field(&st.field_hlcs, "status", incoming_stamp)
            {
                st.status = *new_status;
                set_field_stamp(&mut st.field_hlcs, "status", incoming_stamp);
            }
            Ok(Some(st))
        }

        SyncOpKind::DeleteEntry => {
            let mut st = current.unwrap_or_else(|| EntryState {
                id: entry_id,
                kind: EntryKind::Idea,
                title: String::new(),
                body: String::new(),
                status: None,
                created_hlc: op.hlc,
                updated_hlc: op.hlc,
                deleted_hlc: Some(op.hlc),
                field_hlcs: FieldHlcs::new(),
            });
            st.deleted_hlc = Some(match st.deleted_hlc {
                Some(prev) => prev.max(op.hlc),
                None => op.hlc,
            });
            if op.hlc > st.updated_hlc {
                st.updated_hlc = op.hlc;
            }
            Ok(Some(st))
        }

        _ => Err(CoreError::Merge(format!(
            "op {} ({}) is not an entry op",
            op.op_id,
            op.kind.kind_name()
        ))),
    }
}

/// Merge an Add-Wins OR-Set edge (`added_hlc`, `removed_hlc`) under an add or remove HLC.
fn merge_add_wins(
    current: Option<(Hlc, Option<Hlc>)>,
    hlc: Hlc,
    is_add: bool,
) -> (Hlc, Option<Hlc>) {
    match (current, is_add) {
        (None, true) => (hlc, None),
        (None, false) => (Hlc::ZERO, Some(hlc)),
        (Some((added, removed)), true) => {
            let new_added = added.max(hlc);
            // Add-Wins: an add at >= removed_hlc revives the element and clears removed_hlc.
            let new_removed = removed.filter(|&rem| rem > new_added);
            (new_added, new_removed)
        }
        (Some((added, removed)), false) => {
            let max_removed = Some(removed.map_or(hlc, |r| r.max(hlc)));
            // Add-Wins: a remove only takes effect if strictly newer than added_hlc.
            let new_removed = max_removed.filter(|&rem| rem > added);
            (added, new_removed)
        }
    }
}

/// Merge a tag-targeted [`SyncOp`] (`AddTag` or `RemoveTag`) using Add-Wins OR-Set semantics.
pub fn merge_tag_op(current: Option<TagState>, op: &SyncOp) -> Result<Option<TagState>> {
    let is_add = match &op.kind {
        SyncOpKind::AddTag { .. } => true,
        SyncOpKind::RemoveTag { .. } => false,
        _ => {
            return Err(CoreError::Merge(format!(
                "op {} ({}) is not a tag op",
                op.op_id,
                op.kind.kind_name()
            )));
        }
    };
    let cur = current.map(|s| (s.added_hlc, s.removed_hlc));
    let (added_hlc, removed_hlc) = merge_add_wins(cur, op.hlc, is_add);
    Ok(Some(TagState {
        added_hlc,
        removed_hlc,
    }))
}

/// Merge a link-targeted [`SyncOp`] (`AddLink` or `RemoveLink`) using Add-Wins OR-Set semantics.
pub fn merge_link_op(current: Option<LinkState>, op: &SyncOp) -> Result<Option<LinkState>> {
    let is_add = match &op.kind {
        SyncOpKind::AddLink { .. } => true,
        SyncOpKind::RemoveLink { .. } => false,
        _ => {
            return Err(CoreError::Merge(format!(
                "op {} ({}) is not a link op",
                op.op_id,
                op.kind.kind_name()
            )));
        }
    };
    let cur = current.map(|s| (s.added_hlc, s.removed_hlc));
    let (added_hlc, removed_hlc) = merge_add_wins(cur, op.hlc, is_add);
    Ok(Some(LinkState {
        added_hlc,
        removed_hlc,
    }))
}

/// Merge a document-reference [`SyncOp`] (`UpsertDocRef` or `DeleteDocRef`).
pub fn merge_doc_ref_op(current: Option<DocRefState>, op: &SyncOp) -> Result<Option<DocRefState>> {
    let doc_id = op.entity_id.as_doc_ref_id();
    let incoming_stamp = HlcStamp {
        hlc: op.hlc,
        device: op.device_id,
    };

    match &op.kind {
        SyncOpKind::UpsertDocRef { doc } => {
            let mut next_doc = doc.clone();
            next_doc.id = doc_id;
            next_doc.updated_hlc = op.hlc;

            match current {
                None => Ok(Some(DocRefState {
                    doc: next_doc,
                    updated_device: op.device_id,
                })),
                Some(cur) => {
                    let cur_stamp = HlcStamp {
                        hlc: cur.doc.updated_hlc,
                        device: cur.updated_device,
                    };
                    // Preserve tombstone if deleted; otherwise LWW by (hlc, device).
                    if cur.doc.deleted_at.is_some() {
                        Ok(Some(cur))
                    } else if incoming_stamp > cur_stamp {
                        Ok(Some(DocRefState {
                            doc: next_doc,
                            updated_device: op.device_id,
                        }))
                    } else {
                        Ok(Some(cur))
                    }
                }
            }
        }
        SyncOpKind::DeleteDocRef => {
            let mut st = current.unwrap_or_else(|| DocRefState {
                doc: DocumentRef {
                    id: doc_id,
                    provider: String::new(),
                    uri: String::new(),
                    title: String::new(),
                    mime_type: "text/markdown".to_string(),
                    content_hash: None,
                    summary: String::new(),
                    updated_hlc: op.hlc,
                    deleted_at: Some(op.hlc),
                },
                updated_device: op.device_id,
            });
            st.doc.deleted_at = Some(match st.doc.deleted_at {
                Some(prev) => prev.max(op.hlc),
                None => op.hlc,
            });
            if op.hlc > st.doc.updated_hlc {
                st.doc.updated_hlc = op.hlc;
                st.updated_device = op.device_id;
            }
            Ok(Some(st))
        }
        _ => Err(CoreError::Merge(format!(
            "op {} ({}) is not a doc_ref op",
            op.op_id,
            op.kind.kind_name()
        ))),
    }
}

/// Apply one [`SyncOp`] idempotently into an in-memory [`MergeState`].
///
/// Returns `Ok(true)` if the op was newly applied, or `Ok(false)` if `op.op_id` was already seen.
pub fn apply_op(state: &mut MergeState, op: &SyncOp) -> Result<bool> {
    if state.applied_ops.contains(&op.op_id) {
        return Ok(false);
    }

    match &op.kind {
        SyncOpKind::CreateEntry { .. }
        | SyncOpKind::UpdateEntry { .. }
        | SyncOpKind::DeleteEntry => {
            let id = op.entity_id.as_entry_id();
            let cur = state.entries.remove(&id);
            if let Some(next) = merge_entry_op(cur, op)? {
                state.entries.insert(id, next);
            }
        }
        SyncOpKind::AddTag { tag } | SyncOpKind::RemoveTag { tag } => {
            let key = (op.entity_id.as_entry_id(), tag.clone());
            let cur = state.tags.remove(&key);
            if let Some(next) = merge_tag_op(cur, op)? {
                state.tags.insert(key, next);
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
            let key = (*from, *to, *link_type);
            let cur = state.links.remove(&key);
            if let Some(next) = merge_link_op(cur, op)? {
                state.links.insert(key, next);
            }
        }
        SyncOpKind::UpsertDocRef { .. } | SyncOpKind::DeleteDocRef => {
            let id = op.entity_id.as_doc_ref_id();
            let cur = state.doc_refs.remove(&id);
            if let Some(next) = merge_doc_ref_op(cur, op)? {
                state.doc_refs.insert(id, next);
            }
        }
    }

    state.applied_ops.insert(op.op_id);
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use braint_proto::{SyncEntityType, SyncOpId};
    use uuid::Uuid;

    fn mk_op(device: DeviceId, hlc_ms: u64, entity_id: EntityId, kind: SyncOpKind) -> SyncOp {
        SyncOp {
            op_id: SyncOpId::generate(),
            device_id: device,
            hlc: Hlc::pack(hlc_ms, 0),
            entity_type: kind.entity_type(),
            entity_id,
            kind,
        }
    }

    #[test]
    fn concurrent_lww_different_fields_both_survive() {
        let dev_a = DeviceId(Uuid::from_u128(1));
        let dev_b = DeviceId(Uuid::from_u128(2));
        let id = EntryId::generate();
        let eid = EntityId::from(id);

        let create = mk_op(
            dev_a,
            100,
            eid,
            SyncOpKind::CreateEntry {
                kind: EntryKind::Task,
                title: "Initial".into(),
                body: "".into(),
                status: Some(TaskStatus::Open),
            },
        );
        let edit_title = mk_op(
            dev_a,
            200,
            eid,
            SyncOpKind::UpdateEntry {
                kind: None,
                title: Some("Updated title".into()),
                body: None,
                status: None,
            },
        );
        let edit_status = mk_op(
            dev_b,
            150,
            eid,
            SyncOpKind::UpdateEntry {
                kind: None,
                title: None,
                body: Some("Added body".into()),
                status: Some(Some(TaskStatus::Done)),
            },
        );

        let mut s1 = MergeState::default();
        for op in [&create, &edit_title, &edit_status] {
            apply_op(&mut s1, op).unwrap();
        }

        let mut s2 = MergeState::default();
        for op in [&create, &edit_status, &edit_title] {
            apply_op(&mut s2, op).unwrap();
        }

        let e1 = s1.get_entry(id).unwrap();
        let e2 = s2.get_entry(id).unwrap();
        assert_eq!(e1, e2);
        assert_eq!(e1.title, "Updated title");
        assert_eq!(e1.body, "Added body");
        assert_eq!(e1.status, Some(TaskStatus::Done));
    }

    #[test]
    fn identical_hlc_tie_breaks_by_device_id() {
        let dev_low = DeviceId(Uuid::from_u128(1));
        let dev_high = DeviceId(Uuid::from_u128(2));
        let id = EntryId::generate();
        let eid = EntityId::from(id);

        let create = mk_op(
            dev_low,
            100,
            eid,
            SyncOpKind::CreateEntry {
                kind: EntryKind::Idea,
                title: "Seed".into(),
                body: "".into(),
                status: None,
            },
        );
        let op_low = mk_op(
            dev_low,
            200,
            eid,
            SyncOpKind::UpdateEntry {
                kind: None,
                title: Some("From low".into()),
                body: None,
                status: None,
            },
        );
        let op_high = mk_op(
            dev_high,
            200,
            eid,
            SyncOpKind::UpdateEntry {
                kind: None,
                title: Some("From high".into()),
                body: None,
                status: None,
            },
        );

        let mut s_ab = MergeState::default();
        apply_op(&mut s_ab, &create).unwrap();
        apply_op(&mut s_ab, &op_low).unwrap();
        apply_op(&mut s_ab, &op_high).unwrap();

        let mut s_ba = MergeState::default();
        apply_op(&mut s_ba, &create).unwrap();
        apply_op(&mut s_ba, &op_high).unwrap();
        apply_op(&mut s_ba, &op_low).unwrap();

        assert_eq!(s_ab.get_entry(id).unwrap().title, "From high");
        assert_eq!(s_ba.get_entry(id).unwrap().title, "From high");
    }

    #[test]
    fn add_wins_tags_converge_across_all_permutations() {
        let dev_a = DeviceId(Uuid::from_u128(1));
        let dev_b = DeviceId(Uuid::from_u128(2));
        let id = EntryId::generate();
        let eid = EntityId::from(id);

        let create = mk_op(
            dev_a,
            50,
            eid,
            SyncOpKind::CreateEntry {
                kind: EntryKind::Task,
                title: "T".into(),
                body: "".into(),
                status: Some(TaskStatus::Open),
            },
        );
        let add1 = mk_op(
            dev_a,
            100,
            eid,
            SyncOpKind::AddTag {
                tag: "#urgent".into(),
            },
        );
        let rem = mk_op(
            dev_b,
            200,
            eid,
            SyncOpKind::RemoveTag {
                tag: "#urgent".into(),
            },
        );
        let add2 = mk_op(
            dev_a,
            300,
            eid,
            SyncOpKind::AddTag {
                tag: "#urgent".into(),
            },
        );

        let perms = [
            [&add1, &rem, &add2],
            [&add1, &add2, &rem],
            [&rem, &add1, &add2],
            [&rem, &add2, &add1],
            [&add2, &add1, &rem],
            [&add2, &rem, &add1],
        ];
        for perm in perms {
            let mut st = MergeState::default();
            apply_op(&mut st, &create).unwrap();
            for op in perm {
                apply_op(&mut st, op).unwrap();
            }
            assert_eq!(st.active_tags(id), vec!["#urgent".to_string()]);
        }

        // Concurrent Add and Remove at identical HLC: Add wins regardless of order.
        let conc_add = mk_op(
            dev_a,
            400,
            eid,
            SyncOpKind::AddTag {
                tag: "#rust".into(),
            },
        );
        let conc_rem = mk_op(
            dev_b,
            400,
            eid,
            SyncOpKind::RemoveTag {
                tag: "#rust".into(),
            },
        );
        for pair in [[&conc_add, &conc_rem], [&conc_rem, &conc_add]] {
            let mut st = MergeState::default();
            apply_op(&mut st, pair[0]).unwrap();
            apply_op(&mut st, pair[1]).unwrap();
            assert_eq!(st.active_tags(id), vec!["#rust".to_string()]);
        }
    }

    #[test]
    fn add_wins_links_converge() {
        let dev_a = DeviceId(Uuid::from_u128(1));
        let dev_b = DeviceId(Uuid::from_u128(2));
        let a = EntityId::from(EntryId::generate());
        let b = EntityId::from(EntryId::generate());

        let add = mk_op(
            dev_a,
            100,
            a,
            SyncOpKind::AddLink {
                from: a,
                to: b,
                link_type: LinkType::Blocks,
            },
        );
        let rem = mk_op(
            dev_b,
            100,
            a,
            SyncOpKind::RemoveLink {
                from: a,
                to: b,
                link_type: LinkType::Blocks,
            },
        );
        let mut st = MergeState::default();
        apply_op(&mut st, &rem).unwrap();
        apply_op(&mut st, &add).unwrap();
        assert_eq!(st.active_links_for(a).len(), 1);
        assert_eq!(st.active_links_for(b).len(), 1);

        let rem_later = mk_op(
            dev_b,
            200,
            a,
            SyncOpKind::RemoveLink {
                from: a,
                to: b,
                link_type: LinkType::Blocks,
            },
        );
        apply_op(&mut st, &rem_later).unwrap();
        assert!(st.active_links_for(a).is_empty());
    }

    #[test]
    fn tombstone_wins_over_concurrent_edit_regardless_of_order() {
        let dev_a = DeviceId(Uuid::from_u128(1));
        let dev_b = DeviceId(Uuid::from_u128(2));
        let id = EntryId::generate();
        let eid = EntityId::from(id);

        let create = mk_op(
            dev_a,
            100,
            eid,
            SyncOpKind::CreateEntry {
                kind: EntryKind::Idea,
                title: "A".into(),
                body: "".into(),
                status: None,
            },
        );
        let del = mk_op(dev_a, 150, eid, SyncOpKind::DeleteEntry);
        let edit_after = mk_op(
            dev_b,
            200,
            eid,
            SyncOpKind::UpdateEntry {
                kind: None,
                title: Some("Edited offline".into()),
                body: None,
                status: None,
            },
        );

        let mut s1 = MergeState::default();
        for op in [&create, &del, &edit_after] {
            apply_op(&mut s1, op).unwrap();
        }
        assert!(s1.get_entry(id).is_none());
        assert_eq!(s1.entries.get(&id).unwrap().title, "Edited offline");
        assert_eq!(
            s1.entries.get(&id).unwrap().deleted_hlc,
            Some(Hlc::pack(150, 0))
        );

        let mut s2 = MergeState::default();
        for op in [&edit_after, &del, &create] {
            apply_op(&mut s2, op).unwrap();
        }
        assert!(s2.get_entry(id).is_none());
        assert_eq!(s2.entries.get(&id), s1.entries.get(&id));
    }

    #[test]
    fn duplicate_op_id_is_idempotent() {
        let dev = DeviceId::generate();
        let id = EntryId::generate();
        let eid = EntityId::from(id);
        let op = SyncOp {
            op_id: SyncOpId::generate(),
            device_id: dev,
            hlc: Hlc::pack(100, 0),
            entity_type: SyncEntityType::Entry,
            entity_id: eid,
            kind: SyncOpKind::CreateEntry {
                kind: EntryKind::Note,
                title: "One".into(),
                body: "".into(),
                status: None,
            },
        };

        let mut st = MergeState::default();
        assert!(apply_op(&mut st, &op).unwrap());
        assert!(!apply_op(&mut st, &op).unwrap());
        assert_eq!(st.entries.len(), 1);
    }
}
