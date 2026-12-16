//! Local filesystem Document Provider + debounced `notify` watcher.

use crate::docs::{
    DocumentProvider, default_title_from_uri, extract_title_and_summary, infer_mime_type,
    sanitize_uri, sha256_hex,
};
use crate::server::state::DaemonState;
use crate::{DaemonError, Result};
use async_trait::async_trait;
use braint_proto::{DocumentMeta, DocumentRef, DocumentRefId, Hlc, WsEvent};
use braint_storage::StorageError;
use notify::{Event, EventKind, RecursiveMode, Watcher};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;

/// Stores documents as plain files under `root` (friendly to `nvim`, VS Code, Obsidian).
#[derive(Debug, Clone)]
pub struct LocalFsProvider {
    id: String,
    root: PathBuf,
}

impl LocalFsProvider {
    pub fn new(id: impl Into<String>, root: PathBuf) -> Self {
        Self {
            id: id.into(),
            root,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn resolve_path(&self, uri: &str) -> Result<(String, PathBuf)> {
        let clean = sanitize_uri(uri)?;
        Ok((clean.clone(), self.root.join(&clean)))
    }
}

#[async_trait]
impl DocumentProvider for LocalFsProvider {
    fn id(&self) -> &str {
        &self.id
    }

    async fn put(&self, uri: &str, bytes: &[u8], mime: &str) -> Result<DocumentMeta> {
        let (clean, path) = self.resolve_path(uri)?;
        let hash = sha256_hex(bytes);
        let size_bytes = bytes.len() as u64;
        let title = extract_title_and_summary(&clean, mime, bytes).0;
        let mime_type = mime.to_string();
        let data = bytes.to_vec();

        tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&path, &data)?;
            Ok(())
        })
        .await
        .map_err(|e| DaemonError::Document(format!("local_fs task join failed: {e}")))??;

        Ok(DocumentMeta {
            uri: clean,
            title,
            mime_type,
            size_bytes,
            content_hash: Some(hash),
        })
    }

    async fn get(&self, uri: &str) -> Result<Vec<u8>> {
        let (clean, path) = self.resolve_path(uri)?;
        let res = tokio::task::spawn_blocking(move || std::fs::read(&path))
            .await
            .map_err(|e| DaemonError::Document(format!("local_fs task join failed: {e}")))?;

        match res {
            Ok(bytes) => Ok(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(DaemonError::Storage(
                StorageError::NotFound(format!("document '{clean}' not found in local_fs")),
            )),
            Err(e) => Err(DaemonError::Io(e)),
        }
    }

    async fn delete(&self, uri: &str) -> Result<()> {
        let (_clean, path) = self.resolve_path(uri)?;
        tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            if path.exists() {
                std::fs::remove_file(&path)?;
            }
            Ok(())
        })
        .await
        .map_err(|e| DaemonError::Document(format!("local_fs task join failed: {e}")))??;
        Ok(())
    }

    async fn list(&self, prefix: &str) -> Result<Vec<DocumentMeta>> {
        let clean_prefix = if prefix.trim().is_empty() {
            String::new()
        } else {
            sanitize_uri(prefix)?
        };
        let base = if clean_prefix.is_empty() {
            self.root.clone()
        } else {
            self.root.join(&clean_prefix)
        };
        let root = self.root.clone();

        tokio::task::spawn_blocking(move || -> Result<Vec<DocumentMeta>> {
            let mut out = Vec::new();
            if !base.exists() {
                return Ok(out);
            }
            collect_files(&root, &base, &mut out)?;
            out.sort_by(|a, b| a.uri.cmp(&b.uri));
            Ok(out)
        })
        .await
        .map_err(|e| DaemonError::Document(format!("local_fs list join failed: {e}")))?
    }
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<DocumentMeta>) -> Result<()> {
    if dir.is_file() {
        if let Ok(rel) = dir.strip_prefix(root) {
            let uri = rel.to_string_lossy().replace('\\', "/");
            if !should_ignore_rel(&uri) {
                let bytes = std::fs::read(dir)?;
                let mime = infer_mime_type(&uri);
                out.push(DocumentMeta {
                    title: default_title_from_uri(&uri),
                    size_bytes: bytes.len() as u64,
                    content_hash: Some(sha256_hex(&bytes)),
                    mime_type: mime,
                    uri,
                });
            }
        }
        return Ok(());
    }

    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        if path.is_dir() || path.is_file() {
            collect_files(root, &path, out)?;
        }
    }
    Ok(())
}

fn should_ignore_rel(rel: &str) -> bool {
    if rel.is_empty() {
        return true;
    }
    for seg in rel.split('/') {
        if seg.starts_with('.')
            || seg.ends_with('~')
            || seg.ends_with(".swp")
            || seg.ends_with(".tmp")
        {
            return true;
        }
    }
    false
}

/// Spawn a debounced filesystem watcher that updates `document_refs` and `search_fts`
/// whenever local files are created, modified, or removed outside the API.
pub fn spawn_watcher(
    root: PathBuf,
    provider_id: String,
    state: DaemonState,
) -> Result<JoinHandle<()>> {
    std::fs::create_dir_all(&root)?;
    let root = std::fs::canonicalize(&root).unwrap_or(root);

    let (tx, mut rx) = mpsc::unbounded_channel::<notify::Result<Event>>();
    let mut watcher = notify::recommended_watcher(move |res| {
        let _ = tx.send(res);
    })
    .map_err(|e| DaemonError::Document(format!("failed to create notify watcher: {e}")))?;

    watcher
        .watch(&root, RecursiveMode::Recursive)
        .map_err(|e| DaemonError::Document(format!("failed to watch {}: {e}", root.display())))?;

    let handle = tokio::spawn(async move {
        // Keep `watcher` alive for the lifetime of this task.
        let _watcher_guard = watcher;
        const DEBOUNCE: Duration = Duration::from_millis(250);
        let mut pending: HashMap<PathBuf, Instant> = HashMap::new();
        let mut tick = tokio::time::interval(Duration::from_millis(60));

        loop {
            tokio::select! {
                maybe_ev = rx.recv() => {
                    let Some(ev_res) = maybe_ev else {
                        break;
                    };
                    if let Ok(ev) = ev_res
                        && matches!(
                            ev.kind,
                            EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
                        )
                    {
                        let now = Instant::now();
                        for path in ev.paths {
                            pending.insert(path, now);
                        }
                    }
                }
                _ = tick.tick(), if !pending.is_empty() => {
                    let now = Instant::now();
                    let ready: Vec<PathBuf> = pending
                        .iter()
                        .filter_map(|(p, ts)| {
                            if now.duration_since(*ts) >= DEBOUNCE {
                                Some(p.clone())
                            } else {
                                None
                            }
                        })
                        .collect();

                    for path in ready {
                        pending.remove(&path);
                        if let Err(e) = sync_path(&root, &provider_id, &state, &path).await {
                            tracing::debug!(
                                "watcher sync skipped for {}: {e}",
                                path.display()
                            );
                        }
                    }
                }
            }
        }
    });

    Ok(handle)
}

async fn sync_path(root: &Path, provider_id: &str, state: &DaemonState, path: &Path) -> Result<()> {
    if path.is_dir() {
        let dir_owned = path.to_path_buf();
        let files = tokio::task::spawn_blocking(move || -> std::io::Result<Vec<PathBuf>> {
            let mut files = Vec::new();
            let mut stack = vec![dir_owned];
            while let Some(cur) = stack.pop() {
                for entry in std::fs::read_dir(cur)? {
                    let entry = entry?;
                    let p = entry.path();
                    if entry.file_name().to_string_lossy().starts_with('.') {
                        continue;
                    }
                    if p.is_dir() {
                        stack.push(p);
                    } else if p.is_file() {
                        files.push(p);
                    }
                }
            }
            Ok(files)
        })
        .await
        .map_err(|e| DaemonError::Document(format!("watcher dir walk failed: {e}")))??;

        for file_path in files {
            sync_file(root, provider_id, state, &file_path).await?;
        }
        return Ok(());
    }

    sync_file(root, provider_id, state, path).await
}

async fn sync_file(root: &Path, provider_id: &str, state: &DaemonState, path: &Path) -> Result<()> {
    let Ok(rel) = path.strip_prefix(root) else {
        return Ok(());
    };
    let uri_raw = rel.to_string_lossy().replace('\\', "/");
    if should_ignore_rel(&uri_raw) {
        return Ok(());
    }
    let Ok(uri) = sanitize_uri(&uri_raw) else {
        return Ok(());
    };

    if path.exists() {
        if !path.is_file() {
            return Ok(());
        }
        let path_owned = path.to_path_buf();
        let bytes = tokio::task::spawn_blocking(move || std::fs::read(path_owned))
            .await
            .map_err(|e| DaemonError::Document(format!("watcher read join failed: {e}")))??;
        let hash = sha256_hex(&bytes);

        let existing = state
            .storage
            .get_doc_ref_by_provider_uri(provider_id, &uri)?;
        if existing.as_ref().and_then(|d| d.content_hash.as_deref()) == Some(hash.as_str()) {
            return Ok(());
        }

        let mime = existing
            .as_ref()
            .map(|d| d.mime_type.clone())
            .unwrap_or_else(|| infer_mime_type(&uri));
        let (title, summary) = extract_title_and_summary(&uri, &mime, &bytes);
        let id = existing
            .as_ref()
            .map(|d| d.id)
            .unwrap_or_else(DocumentRefId::generate);

        let saved = state
            .storage
            .upsert_doc_ref(
                "watcher:local_fs",
                DocumentRef {
                    id,
                    provider: provider_id.to_string(),
                    uri,
                    title,
                    mime_type: mime,
                    content_hash: Some(hash),
                    summary,
                    updated_hlc: Hlc::ZERO,
                    deleted_at: None,
                },
            )
            .await?;

        state.publish(WsEvent::DocRefUpserted { doc: saved });
        state.publish_latest_activity();
    } else if let Some(existing) = state
        .storage
        .get_doc_ref_by_provider_uri(provider_id, &uri)?
    {
        let deleted_at = state
            .storage
            .delete_doc_ref("watcher:local_fs", existing.id)
            .await?;
        state.publish(WsEvent::DocRefDeleted {
            id: existing.id,
            deleted_at,
        });
        state.publish_latest_activity();
    }

    Ok(())
}
