mod common;

use braint_proto::{
    CreateEntryRequest, CreateLinkRequest, EntityId, EntryKind, LinkDirection, LinkType,
};

#[tokio::test]
async fn link_canonical_and_inverse_directions_roundtrip() {
    let handle = common::spawn_test_daemon().await;

    let a = handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Task,
            title: "Parent task".into(),
            body: String::new(),
            status: None,
            tags: vec![],
        })
        .await
        .unwrap();
    let b = handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Task,
            title: "Child task".into(),
            body: String::new(),
            status: None,
            tags: vec![],
        })
        .await
        .unwrap();

    // Create child_of(b -> a), which stores canonical parent_of(a -> b).
    let link = handle
        .client
        .add_link(&CreateLinkRequest {
            from: EntityId::from(b.id),
            to: EntityId::from(a.id),
            direction: LinkDirection::ChildOf,
        })
        .await
        .expect("add_link");
    assert_eq!(link.link_type, LinkType::ParentOf);
    assert_eq!(link.from, EntityId::from(a.id));
    assert_eq!(link.to, EntityId::from(b.id));

    let links_a = handle.client.list_links(&a.id.to_string()).await.unwrap();
    assert_eq!(links_a.len(), 1);

    let links_b = handle.client.list_links(&b.id.to_string()).await.unwrap();
    assert_eq!(links_b.len(), 1);

    // Unlink via canonical direction.
    let unlinked = handle
        .client
        .remove_link(&CreateLinkRequest {
            from: EntityId::from(a.id),
            to: EntityId::from(b.id),
            direction: LinkDirection::ParentOf,
        })
        .await
        .expect("remove_link");
    assert!(unlinked.removed);

    let after = handle.client.list_links(&a.id.to_string()).await.unwrap();
    assert!(after.is_empty());
}
