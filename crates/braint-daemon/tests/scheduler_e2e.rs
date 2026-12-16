mod common;

use braint_daemon::scheduler::{check_and_spawn_for_date, deterministic_spawn_id};
use braint_proto::{
    CreateEntryRequest, EntityId, EntryKind, LinkType, ListActivityQuery, SearchQuery, TaskStatus,
};
use chrono::NaiveDate;

#[tokio::test]
async fn recurring_scheduler_spawns_once_deterministically_with_single_activity() {
    let handle = common::spawn_test_daemon_with_options(
        vec![],
        None,
        Some("America/Argentina/Buenos_Aires".into()),
    )
    .await;

    let template = handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Task,
            title: "Daily standup".into(),
            body: "Post async status update".into(),
            status: Some(TaskStatus::Open),
            tags: vec!["repeat:daily".into(), "project:work".into()],
        })
        .await
        .unwrap();

    let today = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
    let count1 = check_and_spawn_for_date(&handle.state, today)
        .await
        .expect("scheduler tick 1");
    assert_eq!(count1, 1, "expected exactly 1 spawned task");

    // Second check on the same day must be a no-op.
    let count2 = check_and_spawn_for_date(&handle.state, today)
        .await
        .expect("scheduler tick 2");
    assert_eq!(count2, 0, "expected 0 spawns on repeat check for same day");

    let expected_id = deterministic_spawn_id(template.id, "2026-12-16");
    let instance = handle
        .client
        .get_entry(&expected_id.to_string())
        .await
        .expect("spawned instance present");
    assert_eq!(instance.kind, EntryKind::Task);
    assert_eq!(instance.status, Some(TaskStatus::Open));
    assert_eq!(instance.title, "Daily standup");
    assert!(instance.has_tag("when:today"));
    assert!(instance.has_tag("project:work"));
    assert!(!instance.has_tag("repeat:daily"));

    // Verify parent_of link from template -> spawned instance.
    let links = handle
        .client
        .list_links(&template.id.to_string())
        .await
        .unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].from, EntityId::from(template.id));
    assert_eq!(links[0].to, EntityId::from(expected_id));
    assert_eq!(links[0].link_type, LinkType::ParentOf);

    // Verify there is only ONE activity_log row for the spawned instance (fixing 0.1 double log).
    let activity = handle
        .client
        .list_activity(&ListActivityQuery {
            limit: Some(50),
            before_seq: None,
        })
        .await
        .unwrap();
    let spawn_activity_count = activity
        .iter()
        .filter(|a| a.entity_id == EntityId::from(expected_id) && a.change_type == "entry_created")
        .count();
    assert_eq!(
        spawn_activity_count, 1,
        "spawned recurring task must log activity exactly once"
    );

    // Total tasks = template + 1 spawned instance.
    let tasks = handle
        .client
        .list_entries(&SearchQuery {
            kind: Some(EntryKind::Task),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(tasks.len(), 2);
}
