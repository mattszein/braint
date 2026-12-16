//! Error types for `braint-storage`.

use thiserror::Error;

/// Errors returned by `braint-storage`.
#[derive(Debug, Error)]
pub enum StorageError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON serialization error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("domain error: {0}")]
    Core(#[from] braint_core::CoreError),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("ambiguous ID prefix '{prefix}' (matched {count} entries)")]
    AmbiguousPrefix { prefix: String, count: usize },
    #[error("invalid ID prefix '{0}'")]
    InvalidPrefix(String),
    #[error("storage writer thread shut down")]
    ChannelClosed,
    #[error("invalid stored data: {0}")]
    InvalidData(String),
}

/// Convenience result alias for `braint-storage`.
pub type Result<T> = std::result::Result<T, StorageError>;
