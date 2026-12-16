mod common;

use braint_proto::{
    CreateEntryRequest, EntryKind, Hlc, SearchQuery, TaskStatus, UpdateEntryRequest,
};

#[tokio::test]
async fn review_lists_done_tasks_since_hlc_threshold() {
    let handle = common::spawn_test_daemon().await;

    let task = handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Task,
            title: "Finish something important".into(),
            body: String::new(),
            status: Some(TaskStatus::Open),
            tags: vec![],
        })
        .await
        .unwrap();

    handle
        .client
        .update_entry(
            &task.id.to_string(),
            &UpdateEntryRequest {
                status: Some(Some(TaskStatus::Done)),
                ..Default::default()
            },
        )
        .await
        .unwrap();

    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let threshold = Hlc::pack(now_ms.saturating_sub(60_000), 0);

    let done = handle
        .client
        .list_entries(&SearchQuery {
            kind: Some(EntryKind::Task),
            status: Some(TaskStatus::Done),
            since_hlc: Some(threshold),
            ..Default::default()
        })
        .await
        .expect("list review");

    assert_eq!(done.len(), 1);
    assert_eq!(done[0].id, task.id);
}

#[tokio::test]
async fn review_empty_when_since_hlc_in_future() {
    let handle = common::spawn_test_daemon().await;

    handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Task,
            title: "Future check".into(),
            body: String::new(),
            status: Some(TaskStatus::Done),
            tags: vec![],
        })
        .await
        .unwrap();

    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let far_future = Hlc::pack(now_ms + 999_999_999, 0);

    let entries = handle
        .client
        .list_entries(&SearchQuery {
            since_hlc: Some(far_future),
            ..Default::default()
        })
        .await
        .unwrap();

    assert!(entries.is_empty());
}
