//! braint-storage — standalone sync-ready SQLite (WAL + FTS5) storage layer.
//!
//! Scaffolded in Phase 0; migrations, writer actor, and op-log persistence are
//! implemented in Phase 1.

use braint_core as _;
use braint_proto as _;
use thiserror::Error;

/// Errors returned by the `braint-storage` crate.
#[derive(Debug, Error)]
pub enum StorageError {
    /// Placeholder error variant for unimplemented Phase 1 storage operations.
    #[error("storage not yet implemented: {0}")]
    Unimplemented(&'static str),
}

/// Convenience result alias for `braint-storage`.
pub type Result<T> = std::result::Result<T, StorageError>;
