//! `braint-daemon` — the background host daemon (`braintd`).
//!
//! Serves HTTP/WebSocket routes + embedded `/mcp` via `axum`, persists via `braint-storage`,
//! manages Document Providers (`local_fs` / `s3`), runs recurring scheduling, and hosts plugins.

pub mod config;
pub mod docs;
pub mod error;
pub mod handler;
pub mod mcp;
pub mod plugin;
pub mod scheduler;
pub mod server;
pub mod sync;

pub use config::{DaemonConfig, load_or_create_device_id};
pub use error::{DaemonError, Result};
