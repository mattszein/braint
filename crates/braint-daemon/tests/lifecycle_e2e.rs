mod common;

use braint_proto::{
    EntryFilter, EntryKind, IngestRequest, IngestResponse, ListRequest, ListResponse,
    METHOD_INGEST, METHOD_LIST, PrincipalTag, Source,
};

#[tokio::test]
async fn todo_done_roundtrip() {
    let mut handle = common::spawn_test_daemon().await;

    // Create a todo.
    let create_req = IngestRequest {
        text: "todo when:today -- finish auth refactor".to_string(),
        source: Source::Cli,
    };
    let create_resp: IngestResponse = handle
        .client
        .send(METHOD_INGEST, &create_req)
        .await
        .expect("ingest todo");
    let entry_id = match create_resp {
        IngestResponse::Committed { entry_id, kind, .. } => {
            assert_eq!(kind, EntryKind::Todo);
            entry_id
        }
        _ => panic!("expected Committed"),
    };

    // Mark it done.
    let done_req = IngestRequest {
        text: format!("done {entry_id}"),
        source: Source::Cli,
    };
    let done_resp: IngestResponse = handle
        .client
        .send(METHOD_INGEST, &done_req)
        .await
        .expect("done");
    assert!(
        matches!(done_resp, IngestResponse::Committed { .. }),
        "expected Committed"
    );

    // Verify status:done in storage.
    let list_req = ListRequest {
        filter: EntryFilter {
            kind: Some(EntryKind::Todo),
            principal_match: vec![PrincipalTag::Status("done".to_string())],
            ..Default::default()
        },
        limit: None,
    };
    let list_resp: ListResponse = handle
        .client
        .send(METHOD_LIST, &list_req)
        .await
        .expect("list");
    assert_eq!(list_resp.entries.len(), 1, "expected exactly one done todo");
    assert_eq!(list_resp.entries[0].id, entry_id);
}

#[tokio::test]
async fn todo_block_then_unblock() {
    let mut handle = common::spawn_test_daemon().await;

    let create_req = IngestRequest {
        text: "todo -- blocked task".to_string(),
        source: Source::Cli,
    };
    let IngestResponse::Committed { entry_id, .. } = handle
        .client
        .send(METHOD_INGEST, &create_req)
        .await
        .expect("ingest")
    else {
        panic!("expected Committed")
    };

    // Block it.
    let block_resp: IngestResponse = handle
        .client
        .send(
            METHOD_INGEST,
            &IngestRequest {
                text: format!("block {entry_id}"),
                source: Source::Cli,
            },
        )
        .await
        .expect("block");
    assert!(matches!(block_resp, IngestResponse::Committed { .. }));

    // Verify blocked.
    let list_resp: ListResponse = handle
        .client
        .send(
            METHOD_LIST,
            &ListRequest {
                filter: EntryFilter {
                    kind: Some(EntryKind::Todo),
                    principal_match: vec![PrincipalTag::Status("blocked".to_string())],
                    ..Default::default()
                },
                limit: None,
            },
        )
        .await
        .expect("list blocked");
    assert_eq!(list_resp.entries.len(), 1);

    // Unblock it.
    handle
        .client
        .send::<IngestRequest, IngestResponse>(
            METHOD_INGEST,
            &IngestRequest {
                text: format!("unblock {entry_id}"),
                source: Source::Cli,
            },
        )
        .await
        .expect("unblock");

    // Verify open again.
    let open_resp: ListResponse = handle
        .client
        .send(
            METHOD_LIST,
            &ListRequest {
                filter: EntryFilter {
                    kind: Some(EntryKind::Todo),
                    principal_match: vec![PrincipalTag::Status("open".to_string())],
                    ..Default::default()
                },
                limit: None,
            },
        )
        .await
        .expect("list open");
    assert_eq!(open_resp.entries.len(), 1);
}

#[tokio::test]
async fn lifecycle_on_wrong_kind_returns_error() {
    let mut handle = common::spawn_test_daemon().await;

    // Create an idea (not lifecycle-bearing).
    let IngestResponse::Committed { entry_id, .. } = handle
        .client
        .send::<IngestRequest, IngestResponse>(
            METHOD_INGEST,
            &IngestRequest {
                text: "idea -- explore CRDTs".to_string(),
                source: Source::Cli,
            },
        )
        .await
        .expect("ingest idea")
    else {
        panic!("expected Committed")
    };

    // Attempt done on an idea — should fail.
    let result = handle
        .client
        .send::<IngestRequest, IngestResponse>(
            METHOD_INGEST,
            &IngestRequest {
                text: format!("done {entry_id}"),
                source: Source::Cli,
            },
        )
        .await;

    assert!(result.is_err(), "done on Idea should return an error");
}

#[tokio::test]
async fn lifecycle_unknown_id_returns_error() {
    let mut handle = common::spawn_test_daemon().await;

    let fake_id = uuid::Uuid::now_v7();
    let result = handle
        .client
        .send::<IngestRequest, IngestResponse>(
            METHOD_INGEST,
            &IngestRequest {
                text: format!("done {fake_id}"),
                source: Source::Cli,
            },
        )
        .await;

    assert!(result.is_err(), "done on unknown id should return error");
}

#[tokio::test]
async fn done_is_idempotent() {
    let mut handle = common::spawn_test_daemon().await;

    let IngestResponse::Committed { entry_id, .. } = handle
        .client
        .send::<IngestRequest, IngestResponse>(
            METHOD_INGEST,
            &IngestRequest {
                text: "todo -- idempotent task".to_string(),
                source: Source::Cli,
            },
        )
        .await
        .expect("ingest")
    else {
        panic!("expected Committed")
    };

    for _ in 0..3 {
        handle
            .client
            .send::<IngestRequest, IngestResponse>(
                METHOD_INGEST,
                &IngestRequest {
                    text: format!("done {entry_id}"),
                    source: Source::Cli,
                },
            )
            .await
            .expect("done should be idempotent");
    }

    // Still one entry, status done.
    let list_resp: ListResponse = handle
        .client
        .send(
            METHOD_LIST,
            &ListRequest {
                filter: EntryFilter {
                    kind: Some(EntryKind::Todo),
                    principal_match: vec![PrincipalTag::Status("done".to_string())],
                    ..Default::default()
                },
                limit: None,
            },
        )
        .await
        .expect("list");
    assert_eq!(list_resp.entries.len(), 1);
    let tags = &list_resp.entries[0].tags.principal;
    let status_count = tags
        .iter()
        .filter(|t| matches!(t, PrincipalTag::Status(_)))
        .count();
    assert_eq!(status_count, 1, "only one status: tag after repeated done");
}
