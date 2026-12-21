//! braint-storage — standalone sync-ready SQLite (WAL + FTS5) storage layer.
//!
//! Reusable across host daemons (`braintd`) and offline-first mobile apps.
//! Owns a dedicated OS writer actor thread and a WAL read-only connection pool.

pub mod error;
pub mod fts;
pub mod handle;
pub mod migrations;
pub mod ops;
pub mod pool;
pub mod prefix;
pub mod queries;

pub use error::{Result, StorageError};
pub use handle::StorageHandle;
pub use ops::ApplyOpsOutcome;
