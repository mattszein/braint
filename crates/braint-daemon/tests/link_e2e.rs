mod common;

use braint_proto::{
    IngestRequest, IngestResponse, LinkRequest, LinkResponse, LinkType, ListLinksRequest,
    ListLinksResponse, METHOD_INGEST, METHOD_LINK, METHOD_LIST_LINKS, METHOD_UNLINK, Source,
    UnlinkRequest, UnlinkResponse,
};

#[tokio::test]
async fn link_and_list_roundtrip() {
    let mut handle = common::spawn_test_daemon().await;

    // Create two entries.
    let a: IngestResponse = handle
        .client
        .send(
            METHOD_INGEST,
            &IngestRequest {
                text: "idea A".to_string(),
                source: Source::Cli,
            },
        )
        .await
        .expect("ingest A");
    let b: IngestResponse = handle
        .client
        .send(
            METHOD_INGEST,
            &IngestRequest {
                text: "idea B".to_string(),
                source: Source::Cli,
            },
        )
        .await
        .expect("ingest B");

    let id_a = match a {
        IngestResponse::Committed { entry_id, .. } => entry_id,
        _ => panic!("expected Committed for A"),
    };
    let id_b = match b {
        IngestResponse::Committed { entry_id, .. } => entry_id,
        _ => panic!("expected Committed for B"),
    };

    // Link A → B as relates_to.
    let _link: LinkResponse = handle
        .client
        .send(
            METHOD_LINK,
            &LinkRequest {
                from: id_a,
                to: id_b,
                link_type: LinkType::RelatesTo,
            },
        )
        .await
        .expect("link A→B");

    // List links for A.
    let resp_a: ListLinksResponse = handle
        .client
        .send(METHOD_LIST_LINKS, &ListLinksRequest { entry_id: id_a })
        .await
        .expect("list links for A");
    assert_eq!(resp_a.links.len(), 1);
    assert_eq!(resp_a.links[0].from, id_a);
    assert_eq!(resp_a.links[0].to, id_b);
    assert_eq!(resp_a.links[0].link_type, LinkType::RelatesTo);

    // List links for B (also appears because query is bidirectional).
    let resp_b: ListLinksResponse = handle
        .client
        .send(METHOD_LIST_LINKS, &ListLinksRequest { entry_id: id_b })
        .await
        .expect("list links for B");
    assert_eq!(resp_b.links.len(), 1, "link also visible from B side");
}

#[tokio::test]
async fn unlink_removes_link() {
    let mut handle = common::spawn_test_daemon().await;

    let a: IngestResponse = handle
        .client
        .send(
            METHOD_INGEST,
            &IngestRequest {
                text: "idea X".to_string(),
                source: Source::Cli,
            },
        )
        .await
        .unwrap();
    let b: IngestResponse = handle
        .client
        .send(
            METHOD_INGEST,
            &IngestRequest {
                text: "idea Y".to_string(),
                source: Source::Cli,
            },
        )
        .await
        .unwrap();

    let id_a = match a {
        IngestResponse::Committed { entry_id, .. } => entry_id,
        _ => panic!(),
    };
    let id_b = match b {
        IngestResponse::Committed { entry_id, .. } => entry_id,
        _ => panic!(),
    };

    handle
        .client
        .send::<LinkRequest, LinkResponse>(
            METHOD_LINK,
            &LinkRequest {
                from: id_a,
                to: id_b,
                link_type: LinkType::Blocks,
            },
        )
        .await
        .unwrap();

    let before: ListLinksResponse = handle
        .client
        .send(METHOD_LIST_LINKS, &ListLinksRequest { entry_id: id_a })
        .await
        .unwrap();
    assert_eq!(before.links.len(), 1);

    let _: UnlinkResponse = handle
        .client
        .send(
            METHOD_UNLINK,
            &UnlinkRequest {
                from: id_a,
                to: id_b,
                link_type: LinkType::Blocks,
            },
        )
        .await
        .unwrap();

    let after: ListLinksResponse = handle
        .client
        .send(METHOD_LIST_LINKS, &ListLinksRequest { entry_id: id_a })
        .await
        .unwrap();
    assert_eq!(after.links.len(), 0, "link removed after unlink");
}

#[tokio::test]
async fn link_unknown_entry_returns_error() {
    let mut handle = common::spawn_test_daemon().await;

    let a: IngestResponse = handle
        .client
        .send(
            METHOD_INGEST,
            &IngestRequest {
                text: "idea Z".to_string(),
                source: Source::Cli,
            },
        )
        .await
        .unwrap();
    let id_a = match a {
        IngestResponse::Committed { entry_id, .. } => entry_id,
        _ => panic!(),
    };
    let fake_id = braint_proto::EntryId(uuid::Uuid::now_v7());

    let result = handle
        .client
        .send::<LinkRequest, LinkResponse>(
            METHOD_LINK,
            &LinkRequest {
                from: id_a,
                to: fake_id,
                link_type: LinkType::RelatesTo,
            },
        )
        .await;

    assert!(result.is_err(), "linking to unknown entry should fail");
}
