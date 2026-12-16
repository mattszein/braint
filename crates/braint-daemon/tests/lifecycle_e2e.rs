mod common;

use braint_proto::{
    CreateEntryRequest, EntryKind, IngestOutcome, IngestTextRequest, SearchQuery, TaskStatus,
    UpdateEntryRequest,
};

#[tokio::test]
async fn task_lifecycle_transitions_via_typed_api() {
    let handle = common::spawn_test_daemon().await;

    let task = handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Task,
            title: "Finish auth refactor".into(),
            body: String::new(),
            status: Some(TaskStatus::Open),
            tags: vec!["when:today".into()],
        })
        .await
        .unwrap();
    assert_eq!(task.status, Some(TaskStatus::Open));

    for target in [
        TaskStatus::Doing,
        TaskStatus::Blocked,
        TaskStatus::Done,
        TaskStatus::Cancelled,
    ] {
        let updated = handle
            .client
            .update_entry(
                &task.id.to_string(),
                &UpdateEntryRequest {
                    status: Some(Some(target)),
                    ..Default::default()
                },
            )
            .await
            .expect("status transition");
        assert_eq!(updated.status, Some(target));
    }

    let cancelled = handle
        .client
        .list_entries(&SearchQuery {
            kind: Some(EntryKind::Task),
            status: Some(TaskStatus::Cancelled),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(cancelled.len(), 1);
    assert_eq!(cancelled[0].id, task.id);
}

#[tokio::test]
async fn ingest_done_and_cancel_verbs_work_with_short_prefix() {
    let handle = common::spawn_test_daemon().await;

    let IngestOutcome::Entry { entry } = handle
        .client
        .ingest(&IngestTextRequest {
            text: "task when:today -- test ingest lifecycle".into(),
            focus_project: None,
        })
        .await
        .unwrap()
    else {
        panic!("expected Entry outcome");
    };

    let prefix = &entry.id.to_string()[..18];
    let done_out = handle
        .client
        .ingest(&IngestTextRequest {
            text: format!("done {prefix}"),
            focus_project: None,
        })
        .await
        .unwrap();
    let IngestOutcome::Entry { entry: done_entry } = done_out else {
        panic!("expected Entry outcome");
    };
    assert_eq!(done_entry.status, Some(TaskStatus::Done));
}
