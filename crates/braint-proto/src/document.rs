//! Document reference wire types for pluggable Document Providers.

use crate::{DocumentRefId, Hlc};
use serde::{Deserialize, Serialize};

/// Lightweight metadata pointer to a file managed by a `DocumentProvider`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentRef {
    pub id: DocumentRefId,
    pub provider: String,
    pub uri: String,
    pub title: String,
    pub mime_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
    #[serde(default)]
    pub summary: String,
    pub updated_hlc: Hlc,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<Hlc>,
}

/// Provider-level object metadata returned by `DocumentProvider` operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentMeta {
    pub uri: String,
    pub title: String,
    pub mime_type: String,
    pub size_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
}
