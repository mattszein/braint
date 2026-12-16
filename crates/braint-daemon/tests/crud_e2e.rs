mod common;

use braint_proto::{
    EntryKind, IngestRequest, IngestResponse, ListRequest, ListResponse, METHOD_INGEST,
    METHOD_LIST, PrincipalTag, Source,
};

// ── helpers ──────────────────────────────────────────────────────────────────

async fn ingest(handle: &mut common::TestDaemonHandle, text: &str) -> braint_proto::EntryId {
    let resp: IngestResponse = handle
        .client
        .send(
            METHOD_INGEST,
            &IngestRequest {
                text: text.to_string(),
                source: Source::Cli,
            },
        )
        .await
        .expect("ingest");
    match resp {
        IngestResponse::Committed { entry_id, .. } => entry_id,
        _ => panic!("expected Committed"),
    }
}

// ── view ─────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn view_returns_entry() {
    let mut handle = common::spawn_test_daemon().await;
    let id = ingest(&mut handle, "idea -- check crdt sync").await;

    let resp: IngestResponse = handle
        .client
        .send(
            METHOD_INGEST,
            &IngestRequest {
                text: format!("view {id}"),
                source: Source::Cli,
            },
        )
        .await
        .expect("view");
    let IngestResponse::Committed { entry_id, body, .. } = resp else {
        panic!("expected Committed");
    };
    assert_eq!(entry_id, id);
    assert_eq!(body, "check crdt sync");
}

#[tokio::test]
async fn view_unknown_id_returns_error() {
    let mut handle = common::spawn_test_daemon().await;
    let fake = uuid::Uuid::now_v7();
    let result = handle
        .client
        .send::<IngestRequest, IngestResponse>(
            METHOD_INGEST,
            &IngestRequest {
                text: format!("view {fake}"),
                source: Source::Cli,
            },
        )
        .await;
    assert!(result.is_err(), "view on unknown ID should error");
}

// ── update ────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn update_replaces_body() {
    let mut handle = common::spawn_test_daemon().await;
    let id = ingest(&mut handle, "idea -- original body").await;

    let resp: IngestResponse = handle
        .client
        .send(
            METHOD_INGEST,
            &IngestRequest {
                text: format!("update {id} -- updated body"),
                source: Source::Cli,
            },
        )
        .await
        .expect("update");
    let IngestResponse::Committed { body, .. } = resp else {
        panic!("expected Committed")
    };
    assert_eq!(body, "updated body");

    // Verify via view.
    let view_resp: IngestResponse = handle
        .client
        .send(
            METHOD_INGEST,
            &IngestRequest {
                text: format!("view {id}"),
                source: Source::Cli,
            },
        )
        .await
        .expect("view after update");
    let IngestResponse::Committed { body: body2, .. } = view_resp else {
        panic!()
    };
    assert_eq!(body2, "updated body");
}

#[tokio::test]
async fn update_without_separator_preserves_body() {
    let mut handle = common::spawn_test_daemon().await;
    let id = ingest(&mut handle, "idea -- original body").await;
    // No `--`: id parsed from body first token, body left unchanged (kind-only path).
    let resp: IngestResponse = handle
        .client
        .send::<IngestRequest, IngestResponse>(
            METHOD_INGEST,
            &IngestRequest {
                text: format!("update {id} kind:todo"),
                source: Source::Cli,
            },
        )
        .await
        .expect("update without -- should succeed");
    match resp {
        IngestResponse::Committed { body, .. } => {
            assert_eq!(body, "original body", "body should be unchanged");
        }
        _ => panic!("expected Committed"),
    }
}

// ── delete ────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn delete_removes_entry() {
    let mut handle = common::spawn_test_daemon().await;
    let id = ingest(&mut handle, "idea -- to be deleted").await;

    // Confirm it exists.
    assert_eq!(common::query_count(&handle.db_path, id), 1);

    let resp: IngestResponse = handle
        .client
        .send(
            METHOD_INGEST,
            &IngestRequest {
                text: format!("delete {id}"),
                source: Source::Cli,
            },
        )
        .await
        .expect("delete");
    assert!(matches!(resp, IngestResponse::Committed { .. }));

    // Confirm it's gone from SQLite.
    assert_eq!(common::query_count(&handle.db_path, id), 0);

    // Subsequent view should error.
    let result = handle
        .client
        .send::<IngestRequest, IngestResponse>(
            METHOD_INGEST,
            &IngestRequest {
                text: format!("view {id}"),
                source: Source::Cli,
            },
        )
        .await;
    assert!(result.is_err(), "view after delete should error");
}

// ── tag ───────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn tag_adds_principal_tag() {
    let mut handle = common::spawn_test_daemon().await;
    let id = ingest(&mut handle, "todo -- wire up auth").await;

    handle
        .client
        .send::<IngestRequest, IngestResponse>(
            METHOD_INGEST,
            &IngestRequest {
                text: format!("tag {id} priority:high"),
                source: Source::Cli,
            },
        )
        .await
        .expect("tag");

    let list_resp: ListResponse = handle
        .client
        .send(
            METHOD_LIST,
            &ListRequest {
                filter: braint_proto::EntryFilter {
                    kind: Some(EntryKind::Task),
                    principal_match: vec![PrincipalTag::Priority("high".to_string())],
                    ..Default::default()
                },
                limit: None,
            },
        )
        .await
        .expect("list");
    assert_eq!(list_resp.entries.len(), 1);
    assert_eq!(list_resp.entries[0].id, id);
}

#[tokio::test]
async fn tag_deduplicates_same_prefix() {
    let mut handle = common::spawn_test_daemon().await;
    let id = ingest(&mut handle, "todo -- task with status").await;

    // Set status:blocked.
    handle
        .client
        .send::<IngestRequest, IngestResponse>(
            METHOD_INGEST,
            &IngestRequest {
                text: format!("tag {id} status:blocked"),
                source: Source::Cli,
            },
        )
        .await
        .expect("tag blocked");

    // Set status:done — should replace, not add.
    handle
        .client
        .send::<IngestRequest, IngestResponse>(
            METHOD_INGEST,
            &IngestRequest {
                text: format!("tag {id} status:done"),
                source: Source::Cli,
            },
        )
        .await
        .expect("tag done");

    // Only one status: tag should remain.
    let list_resp: ListResponse = handle
        .client
        .send(
            METHOD_LIST,
            &ListRequest {
                filter: braint_proto::EntryFilter {
                    kind: Some(EntryKind::Task),
                    ..Default::default()
                },
                limit: None,
            },
        )
        .await
        .expect("list");
    assert_eq!(list_resp.entries.len(), 1);
    let status_count = list_resp.entries[0]
        .tags
        .principal
        .iter()
        .filter(|t| matches!(t, PrincipalTag::Status(_)))
        .count();
    assert_eq!(status_count, 1, "only one status: tag after two tag calls");
    assert!(
        list_resp.entries[0]
            .tags
            .principal
            .iter()
            .any(|t| matches!(t, PrincipalTag::Status(s) if s == "done")),
        "final status should be done"
    );
}

// ── untag ─────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn untag_removes_principal_tag() {
    let mut handle = common::spawn_test_daemon().await;
    let id = ingest(&mut handle, "todo priority:high -- remove priority").await;

    handle
        .client
        .send::<IngestRequest, IngestResponse>(
            METHOD_INGEST,
            &IngestRequest {
                text: format!("untag {id} priority:high"),
                source: Source::Cli,
            },
        )
        .await
        .expect("untag");

    let list_resp: ListResponse = handle
        .client
        .send(
            METHOD_LIST,
            &ListRequest {
                filter: braint_proto::EntryFilter {
                    kind: Some(EntryKind::Task),
                    principal_match: vec![PrincipalTag::Priority("high".to_string())],
                    ..Default::default()
                },
                limit: None,
            },
        )
        .await
        .expect("list");
    assert_eq!(
        list_resp.entries.len(),
        0,
        "priority:high should be removed"
    );
}

// ── project: in tag verb ───────────────────────────────────────────────────────

#[tokio::test]
async fn tag_with_project_sets_project_field() {
    let mut handle = common::spawn_test_daemon().await;
    let id = ingest(&mut handle, "idea -- implement search").await;

    // Assign project via the tag verb using `project:` prefix.
    handle
        .client
        .send::<IngestRequest, IngestResponse>(
            METHOD_INGEST,
            &IngestRequest {
                text: format!("tag {id} project:braint"),
                source: Source::Cli,
            },
        )
        .await
        .expect("tag project");

    let list_resp: ListResponse = handle
        .client
        .send(
            METHOD_LIST,
            &ListRequest {
                filter: braint_proto::EntryFilter::default(),
                limit: None,
            },
        )
        .await
        .expect("list");

    let entry = list_resp
        .entries
        .iter()
        .find(|e| e.id == id)
        .expect("entry not found");
    assert_eq!(
        entry.project.as_ref().map(|p| p.0.as_str()),
        Some("braint"),
        "project field must be set by `tag <id> project:braint`"
    );
}
