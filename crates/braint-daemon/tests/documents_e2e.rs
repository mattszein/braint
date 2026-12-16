mod common;

use base64::Engine as _;
use braint_api::ApiError;
use braint_daemon::docs::local_fs;
use braint_daemon::docs::registry::DocRouteRule;
use braint_proto::{
    CreateEntryRequest, EntryKind, LinkType, ListDocumentsQuery, SaveDocumentRequest, SearchQuery,
};
use std::time::Duration;

#[tokio::test]
async fn local_fs_save_read_raw_link_and_delete_roundtrip() {
    let handle = common::spawn_test_daemon().await;

    let task = handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Task,
            title: "Review phase 3 spec".into(),
            body: String::new(),
            status: None,
            tags: vec!["project:braint".into()],
        })
        .await
        .unwrap();

    let md = "# Migration Plan\n\nStep 1: Mount rmcp on /mcp\nStep 2: Watch docs dir\n";
    let doc = handle
        .client
        .save_document(&SaveDocumentRequest {
            uri: "migration-plan.md".into(),
            title: None,
            mime_type: None,
            provider: None,
            project: Some("braint".into()),
            content_base64: base64::engine::general_purpose::STANDARD.encode(md.as_bytes()),
            summary: None,
            link_entry_id: Some(task.id),
        })
        .await
        .expect("save_document");

    assert_eq!(doc.provider, "local_fs");
    assert_eq!(doc.uri, "braint/migration-plan.md");
    assert_eq!(doc.title, "Migration Plan");
    assert_eq!(doc.mime_type, "text/markdown");
    assert!(doc.content_hash.is_some());
    assert!(handle.docs_dir.join("braint/migration-plan.md").exists());

    // Fetch via short hex prefix
    let short_prefix = &doc.id.to_string()[..18];
    let fetched_meta = handle.client.get_document(short_prefix).await.unwrap();
    assert_eq!(fetched_meta.id, doc.id);

    let fetched_content = handle
        .client
        .get_document_content(short_prefix)
        .await
        .unwrap();
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(fetched_content.content_base64)
        .unwrap();
    assert_eq!(String::from_utf8(decoded).unwrap(), md);

    // Raw HTTP endpoint
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let raw_resp = http
        .get(format!(
            "{}/api/v1/documents/{short_prefix}/raw",
            handle.base_url
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(raw_resp.status(), 200);
    assert_eq!(raw_resp.text().await.unwrap(), md);

    // Search finds both entry and document
    let search = handle
        .client
        .search(&SearchQuery {
            q: Some("Migration".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(search.documents.len(), 1);
    assert_eq!(search.documents[0].id, doc.id);

    // Document link to task is visible from both sides
    let links = handle
        .client
        .list_document_links(short_prefix)
        .await
        .unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].link_type, LinkType::RelatesTo);

    // Delete tombstones ref and removes local file
    handle.client.delete_document(short_prefix).await.unwrap();
    assert!(!handle.docs_dir.join("braint/migration-plan.md").exists());
    let err = handle.client.get_document(short_prefix).await.unwrap_err();
    assert!(matches!(err, ApiError::Api { status: 404, .. }));
}

#[tokio::test]
async fn multi_provider_routing_routes_images_to_s3_with_local_cache() {
    let routes = vec![
        DocRouteRule {
            provider: "s3".into(),
            mime_prefix: Some("image/".into()),
            glob: None,
        },
        DocRouteRule {
            provider: "local_fs".into(),
            mime_prefix: None,
            glob: Some("**/*.md".into()),
        },
    ];
    let handle = common::spawn_test_daemon_with_s3_routes(routes).await;

    // Markdown routes to local_fs
    let md_doc = handle
        .client
        .save_document(&SaveDocumentRequest {
            uri: "readme.md".into(),
            title: None,
            mime_type: None,
            provider: None,
            project: Some("homelab".into()),
            content_base64: base64::engine::general_purpose::STANDARD.encode(b"# Homelab\nNotes"),
            summary: None,
            link_entry_id: None,
        })
        .await
        .unwrap();
    assert_eq!(md_doc.provider, "local_fs");

    // PNG image routes automatically to s3 and writes through to local cache_dir
    let fake_png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3];
    let img_doc = handle
        .client
        .save_document(&SaveDocumentRequest {
            uri: "rack.png".into(),
            title: Some("Homelab Rack".into()),
            mime_type: None,
            provider: None,
            project: Some("homelab".into()),
            content_base64: base64::engine::general_purpose::STANDARD.encode(&fake_png),
            summary: None,
            link_entry_id: None,
        })
        .await
        .unwrap();
    assert_eq!(img_doc.provider, "s3");
    assert_eq!(img_doc.mime_type, "image/png");
    assert!(handle.cache_dir.join("homelab/rack.png").exists());

    // Delete cache file to verify read-through fetches from S3 and repopulates cache
    std::fs::remove_file(handle.cache_dir.join("homelab/rack.png")).unwrap();
    let fetched = handle
        .client
        .get_document_content(&img_doc.id.to_string())
        .await
        .unwrap();
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(fetched.content_base64)
        .unwrap();
    assert_eq!(decoded, fake_png);
    assert!(handle.cache_dir.join("homelab/rack.png").exists());
}

#[tokio::test]
async fn local_fs_watcher_reindexes_disk_edits_and_deletes() {
    let handle = common::spawn_test_daemon().await;
    let watcher = local_fs::spawn_watcher(
        handle.docs_dir.clone(),
        "local_fs".into(),
        handle.state.clone(),
    )
    .expect("spawn_watcher");

    // Let inotify watch register cleanly
    tokio::time::sleep(Duration::from_millis(80)).await;

    // Write a new markdown file directly on disk (simulating nvim / Obsidian edit)
    let proj_dir = handle.docs_dir.join("braint");
    std::fs::create_dir_all(&proj_dir).unwrap();
    let file_path = proj_dir.join("watched.md");
    std::fs::write(&file_path, "# Watched Design\n\nInitial quantum summary\n").unwrap();

    let mut initial_hash = None;
    for _ in 0..40 {
        let docs = handle
            .client
            .list_documents(&ListDocumentsQuery {
                q: Some("quantum".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        if let Some(d) = docs.first() {
            assert_eq!(d.uri, "braint/watched.md");
            assert_eq!(d.title, "Watched Design");
            initial_hash = d.content_hash.clone();
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let first_hash = initial_hash.expect("watcher should index newly created disk file");

    // Modify file on disk and verify updated hash & FTS summary
    std::fs::write(
        &file_path,
        "# Watched Design\n\nUpdated nebula architecture\n",
    )
    .unwrap();
    let mut updated = false;
    for _ in 0..40 {
        let docs = handle
            .client
            .list_documents(&ListDocumentsQuery {
                q: Some("nebula".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        if let Some(d) = docs.first()
            && d.content_hash.as_deref() != Some(&first_hash)
        {
            updated = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(updated, "watcher should re-index modified markdown file");

    // Remove file on disk and verify DocumentRef tombstone
    std::fs::remove_file(&file_path).unwrap();
    let mut deleted = false;
    for _ in 0..40 {
        let docs = handle
            .client
            .list_documents(&ListDocumentsQuery {
                project: Some("braint".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        if docs.is_empty() {
            deleted = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        deleted,
        "watcher should soft-delete DocumentRef on file removal"
    );

    watcher.abort();
}
