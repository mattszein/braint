mod common;

use braint_proto::{EntryKind, IngestOutcome, IngestTextRequest};

#[tokio::test]
async fn ingest_creates_row_in_sqlite() {
    let handle = common::spawn_test_daemon().await;

    let outcome = handle
        .client
        .ingest(&IngestTextRequest {
            text: "idea explore CRDTs for sync".to_string(),
            focus_project: None,
        })
        .await
        .unwrap();

    let IngestOutcome::Entry { entry } = outcome else {
        panic!("expected Entry outcome, got {outcome:?}");
    };
    assert_eq!(entry.kind, EntryKind::Note);
    assert!(entry.has_tag("#idea"));
    assert_eq!(entry.title, "explore CRDTs for sync");
    assert_eq!(common::query_active_count(&handle.db_path, entry.id), 1);
}

#[tokio::test]
async fn ingest_shorthand_without_verb_defaults_to_idea_and_ignores_focus() {
    let handle = common::spawn_test_daemon().await;

    let outcome = handle
        .client
        .ingest(&IngestTextRequest {
            text: "look into solar battery backup".to_string(),
            focus_project: Some("braint".to_string()),
        })
        .await
        .unwrap();

    let IngestOutcome::Entry { entry } = outcome else {
        panic!("expected Entry outcome");
    };
    assert_eq!(entry.kind, EntryKind::Note);
    assert!(entry.has_tag("#idea"));
    assert!(
        entry.first_project().is_none(),
        "ideas stay in Scratch by default"
    );
}

#[tokio::test]
async fn ingest_task_and_note_inherit_focus_project() {
    let handle = common::spawn_test_daemon().await;

    let task_out = handle
        .client
        .ingest(&IngestTextRequest {
            text: r#"task when:today #tests "add HLC tests""#.to_string(),
            focus_project: Some("braint".to_string()),
        })
        .await
        .unwrap();
    let IngestOutcome::Entry { entry: task } = task_out else {
        panic!("expected Entry outcome");
    };
    assert_eq!(task.kind, EntryKind::Task);
    assert_eq!(task.first_project(), Some("braint"));
    assert!(task.has_tag("when:today"));
    assert!(task.has_tag("#tests"));

    let note_out = handle
        .client
        .ingest(&IngestTextRequest {
            text: "note -- keep release notes updated".to_string(),
            focus_project: Some("ops".to_string()),
        })
        .await
        .unwrap();
    let IngestOutcome::Entry { entry: note } = note_out else {
        panic!("expected Entry outcome");
    };
    assert_eq!(note.kind, EntryKind::Note);
    assert_eq!(note.first_project(), Some("ops"));
}
