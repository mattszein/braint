mod common;

use braint_proto::{
    EntryFilter, EntryKind, IngestRequest, IngestResponse, ListRequest, ListResponse,
    METHOD_INGEST, METHOD_LIST, PrincipalTag, Source,
};

/// done tasks appear in review (since_ms filter + status:done)
#[tokio::test]
async fn review_lists_done_tasks_since_threshold() {
    let mut handle = common::spawn_test_daemon().await;

    // Create and complete a task.
    let IngestResponse::Committed { entry_id, .. } = handle
        .client
        .send::<IngestRequest, IngestResponse>(
            METHOD_INGEST,
            &IngestRequest {
                text: "task -- finish something important".to_string(),
                source: Source::Cli,
            },
        )
        .await
        .expect("ingest task")
    else {
        panic!("expected Committed")
    };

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
        .expect("mark done");

    // Query: done tasks modified since 1 ms ago — should find our task.
    let threshold = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        - 60_000; // 1 minute ago

    let resp: ListResponse = handle
        .client
        .send(
            METHOD_LIST,
            &ListRequest {
                filter: EntryFilter {
                    kind: Some(EntryKind::Task),
                    principal_match: vec![PrincipalTag::Status("done".to_string())],
                    since_ms: Some(threshold),
                    ..Default::default()
                },
                limit: None,
            },
        )
        .await
        .expect("list review");

    assert_eq!(resp.entries.len(), 1);
    assert_eq!(resp.entries[0].id, entry_id);
}

/// since_ms in far future returns nothing
#[tokio::test]
async fn review_empty_when_since_ms_in_future() {
    let mut handle = common::spawn_test_daemon().await;

    handle
        .client
        .send::<IngestRequest, IngestResponse>(
            METHOD_INGEST,
            &IngestRequest {
                text: "task -- future task".to_string(),
                source: Source::Cli,
            },
        )
        .await
        .unwrap();

    let far_future = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        + 999_999_999;

    let resp: ListResponse = handle
        .client
        .send(
            METHOD_LIST,
            &ListRequest {
                filter: EntryFilter {
                    since_ms: Some(far_future),
                    ..Default::default()
                },
                limit: None,
            },
        )
        .await
        .unwrap();

    assert!(
        resp.entries.is_empty(),
        "nothing created after far future threshold"
    );
}
