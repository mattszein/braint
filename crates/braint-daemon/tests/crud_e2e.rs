mod common;

use braint_api::ApiError;
use braint_proto::{
    CreateEntryRequest, EntryKind, ListActivityQuery, SearchQuery, TagPatchRequest, TaskStatus,
    UpdateEntryRequest,
};

#[tokio::test]
async fn typed_crud_roundtrip_and_prefix_resolution() {
    let handle = common::spawn_test_daemon().await;

    let created = handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Idea,
            title: "Original title".into(),
            body: "Detailed body".into(),
            status: None,
            tags: vec!["project:braint".into(), "#backend".into()],
        })
        .await
        .expect("create_entry");

    let prefix = &created.id.to_string()[..18];
    let fetched = handle
        .client
        .get_entry(prefix)
        .await
        .expect("get_entry by unique prefix");
    assert_eq!(fetched.id, created.id);
    assert_eq!(fetched.title, "Original title");

    let updated = handle
        .client
        .update_entry(
            prefix,
            &UpdateEntryRequest {
                title: Some("Updated title".into()),
                ..Default::default()
            },
        )
        .await
        .expect("update_entry");
    assert_eq!(updated.title, "Updated title");
    assert_eq!(updated.body, "Detailed body");
}

#[tokio::test]
async fn ambiguous_prefix_returns_400_and_unknown_returns_404() {
    let handle = common::spawn_test_daemon().await;

    // Two entries created in quick succession share the same 8-char UUIDv7 ms prefix.
    let _a = handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Idea,
            title: "First".into(),
            body: String::new(),
            status: None,
            tags: vec![],
        })
        .await
        .unwrap();
    let b = handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Idea,
            title: "Second".into(),
            body: String::new(),
            status: None,
            tags: vec![],
        })
        .await
        .unwrap();

    let same_ms_prefix = &b.id.to_string()[..8];
    // Wait: in rare cases across a millisecond boundary they might differ; only assert if they match.
    if _a.id.to_string().starts_with(same_ms_prefix) {
        let err = handle.client.get_entry(same_ms_prefix).await.unwrap_err();
        assert!(
            matches!(err, ApiError::Api { status: 400, .. }),
            "expected 400 bad_request for ambiguous prefix, got {err:?}"
        );
    }

    let missing_err = handle
        .client
        .get_entry(&uuid::Uuid::now_v7().to_string())
        .await
        .unwrap_err();
    assert!(
        matches!(missing_err, ApiError::Api { status: 404, .. }),
        "expected 404 not_found, got {missing_err:?}"
    );
}

#[tokio::test]
async fn soft_delete_tombstones_entry_and_hides_from_get() {
    let handle = common::spawn_test_daemon().await;

    let entry = handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Note,
            title: "Delete me".into(),
            body: String::new(),
            status: None,
            tags: vec![],
        })
        .await
        .unwrap();

    assert_eq!(common::query_active_count(&handle.db_path, entry.id), 1);

    let del = handle
        .client
        .delete_entry(&entry.id.to_string())
        .await
        .expect("delete_entry");
    assert_eq!(del.id, entry.id);

    assert_eq!(common::query_active_count(&handle.db_path, entry.id), 0);

    let err = handle
        .client
        .get_entry(&entry.id.to_string())
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Api { status: 404, .. }));
}

#[tokio::test]
async fn tag_add_remove_readd_and_fts_search() {
    let handle = common::spawn_test_daemon().await;

    let task = handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Task,
            title: "Wire up HTTP router".into(),
            body: "Axum handlers and middleware".into(),
            status: Some(TaskStatus::Open),
            tags: vec!["priority:high".into(), "project:braint".into()],
        })
        .await
        .unwrap();

    // Remove priority:high
    let after_rm = handle
        .client
        .patch_tags(
            &task.id.to_string(),
            &TagPatchRequest {
                add: vec![],
                remove: vec!["priority:high".into()],
            },
        )
        .await
        .unwrap();
    assert!(!after_rm.has_tag("priority:high"));

    // OR-Set re-add priority:high after small delay
    tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    let after_readd = handle
        .client
        .patch_tags(
            &task.id.to_string(),
            &TagPatchRequest {
                add: vec!["priority:high".into()],
                remove: vec![],
            },
        )
        .await
        .unwrap();
    assert!(after_readd.has_tag("priority:high"));

    // Full-text search + project filter
    let resp = handle
        .client
        .search(&SearchQuery {
            q: Some("middleware".into()),
            project: Some("braint".into()),
            ..Default::default()
        })
        .await
        .expect("search");
    assert_eq!(resp.entries.len(), 1);
    assert_eq!(resp.entries[0].id, task.id);

    // Untriaged scratch query excludes project-tagged task
    let scratch = handle
        .client
        .list_entries(&SearchQuery {
            untriaged: true,
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(scratch.is_empty());

    // Activity log pagination
    let activity = handle
        .client
        .list_activity(&ListActivityQuery {
            limit: Some(10),
            before_seq: None,
        })
        .await
        .unwrap();
    assert!(activity.len() >= 3);
}
