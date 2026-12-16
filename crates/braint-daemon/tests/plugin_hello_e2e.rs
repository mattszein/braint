//! End-to-end test for the `hello` plugin over HTTP `/api/v1/ingest`.

mod common;

use braint_proto::{EntryKind, IngestOutcome, IngestTextRequest};
use std::path::PathBuf;

/// Create a temporary directory containing only the hello plugin binary.
fn make_plugin_dir() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let src = common::hello_plugin_path();
    let dst = dir.path().join("braint-plugin-hello");
    std::fs::copy(&src, &dst).expect("failed to copy hello plugin binary");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&dst).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&dst, perms).unwrap();
    }
    let plugin_dir = dir.path().to_path_buf();
    (dir, plugin_dir)
}

#[tokio::test]
async fn hello_plugin_routes_and_responds() {
    let (_dir, plugin_dir) = make_plugin_dir();
    let handle = common::spawn_test_daemon_with_plugins(vec![plugin_dir]).await;

    let outcome = handle
        .client
        .ingest(&IngestTextRequest {
            text: "hello world".to_string(),
            focus_project: None,
        })
        .await
        .unwrap();

    let IngestOutcome::Entry { entry } = outcome else {
        panic!("expected Entry outcome");
    };
    assert_eq!(entry.kind, EntryKind::Idea);
    assert_eq!(entry.title, "hello world");
}

#[tokio::test]
async fn hello_plugin_empty_body() {
    let (_dir, plugin_dir) = make_plugin_dir();
    let handle = common::spawn_test_daemon_with_plugins(vec![plugin_dir]).await;

    let outcome = handle
        .client
        .ingest(&IngestTextRequest {
            text: "hello".to_string(),
            focus_project: None,
        })
        .await
        .unwrap();

    let IngestOutcome::Entry { entry } = outcome else {
        panic!("expected Entry outcome");
    };
    assert_eq!(entry.title, "hello");
}
