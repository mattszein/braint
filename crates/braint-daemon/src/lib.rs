//! `braint-daemon` — the background host daemon (`braintd`).
//!
//! Serves HTTP/WebSocket routes via `axum`, persists via `braint-storage`,
//! runs recurring scheduling, and hosts subprocess plugins over NDJSON stdio.

pub mod config;
pub mod error;
pub mod handler;
pub mod plugin;
pub mod scheduler;
pub mod server;

pub use config::{DaemonConfig, load_or_create_device_id};
pub use error::{DaemonError, Result};
