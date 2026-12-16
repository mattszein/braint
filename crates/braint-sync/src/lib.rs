//! braint-sync — peer watermarks, push/pull op exchange, and hybrid sync engine.
//!
//! Scaffolded in Phase 0; peer op exchange and sync engine are implemented in
//! Phase 5.

use braint_core as _;
use braint_proto as _;
use braint_storage as _;
use thiserror::Error;

/// Errors returned by the `braint-sync` crate.
#[derive(Debug, Error)]
pub enum SyncError {
    /// Placeholder error variant for unimplemented Phase 5 sync operations.
    #[error("sync not yet implemented: {0}")]
    Unimplemented(&'static str),
}

/// Convenience result alias for `braint-sync`.
pub type Result<T> = std::result::Result<T, SyncError>;
