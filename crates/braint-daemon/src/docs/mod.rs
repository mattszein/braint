//! Pluggable Document Providers (`local_fs`, `s3`) + routing registry & watcher.

pub mod local_fs;
pub mod registry;
pub mod s3;
pub mod service;

use crate::{DaemonError, Result};
use async_trait::async_trait;
use braint_proto::DocumentMeta;
use sha2::{Digest, Sha256};

/// Pluggable backend storing long-form document bytes (`local_fs`, `s3`, or future plugins).
#[async_trait]
pub trait DocumentProvider: Send + Sync {
    /// Unique identifier for this provider instance (e.g. `"local_fs"`, `"s3"`).
    fn id(&self) -> &str;

    /// Store `bytes` at `uri` with MIME type `mime`.
    async fn put(&self, uri: &str, bytes: &[u8], mime: &str) -> Result<DocumentMeta>;

    /// Retrieve raw bytes at `uri`.
    async fn get(&self, uri: &str) -> Result<Vec<u8>>;

    /// Delete bytes at `uri` (idempotent if absent).
    async fn delete(&self, uri: &str) -> Result<()>;

    /// List document objects under `prefix`.
    async fn list(&self, prefix: &str) -> Result<Vec<DocumentMeta>>;
}

/// Normalize and validate a provider-relative document URI.
///
/// Rejects empty URIs, absolute paths, and `..` traversal segments.
pub fn sanitize_uri(uri: &str) -> Result<String> {
    let normalized = uri.trim().replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./").trim_matches('/');
    if trimmed.is_empty() {
        return Err(DaemonError::InvalidInput(
            "document uri must not be empty".to_string(),
        ));
    }

    let mut parts = Vec::new();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(DaemonError::InvalidInput(format!(
                "invalid segment in document uri '{uri}'"
            )));
        }
        parts.push(seg);
    }
    Ok(parts.join("/"))
}

/// Compute lowercase hex SHA-256 digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

/// Infer MIME type from file extension in `uri`.
pub fn infer_mime_type(uri: &str) -> String {
    let ext = uri
        .rsplit('.')
        .next()
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "md" | "markdown" => "text/markdown",
        "txt" | "log" | "rs" | "py" | "ts" | "js" | "sh" | "sql" | "csv" => "text/plain",
        "json" => "application/json",
        "toml" => "application/toml",
        "yaml" | "yml" => "application/yaml",
        "html" | "htm" => "text/html",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
    .to_string()
}

/// Derive a fallback title from a normalized URI's filename.
pub fn default_title_from_uri(uri: &str) -> String {
    let file = uri.rsplit('/').next().unwrap_or(uri);
    file.rsplit_once('.')
        .map(|(stem, _)| stem)
        .filter(|s| !s.is_empty())
        .unwrap_or(file)
        .to_string()
}

/// Extract a title & concise summary for text/markdown/json documents.
pub fn extract_title_and_summary(uri: &str, mime: &str, bytes: &[u8]) -> (String, String) {
    let fallback_title = default_title_from_uri(uri);
    let is_textual = mime.starts_with("text/")
        || matches!(
            mime,
            "application/json" | "application/toml" | "application/yaml"
        );
    if !is_textual {
        return (fallback_title, String::new());
    }

    let text = String::from_utf8_lossy(bytes);
    let mut title = None;
    let mut summary_parts = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if title.is_none()
            && let Some(heading) = trimmed.strip_prefix('#')
        {
            let h = heading.trim_start_matches('#').trim();
            if !h.is_empty() {
                title = Some(h.chars().take(120).collect::<String>());
                continue;
            }
        }
        summary_parts.push(trimmed);
        if summary_parts.iter().map(|s| s.len() + 1).sum::<usize>() >= 240 {
            break;
        }
    }

    let resolved_title = title.unwrap_or(fallback_title);
    let summary: String = summary_parts.join(" ").chars().take(240).collect();
    (resolved_title, summary)
}
