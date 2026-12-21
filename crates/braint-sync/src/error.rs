//! Sync errors for `braint-sync`.

use thiserror::Error;

/// Errors returned by [`crate::SyncEngine`], transport, and op exchange helpers.
#[derive(Debug, Error)]
pub enum SyncError {
    #[error("storage error: {0}")]
    Storage(#[from] braint_storage::StorageError),

    #[error("HTTP transport error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("WebSocket transport error: {0}")]
    WebSocket(#[from] tokio_tungstenite::tungstenite::Error),

    #[error("JSON serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("invalid peer URL '{0}': {1}")]
    InvalidUrl(String, String),

    #[error("remote peer returned HTTP {status}: {message}")]
    RemoteStatus { status: u16, message: String },

    #[error("sync protocol error: {0}")]
    Protocol(String),
}

/// Convenience result alias for `braint-sync`.
pub type Result<T> = std::result::Result<T, SyncError>;
