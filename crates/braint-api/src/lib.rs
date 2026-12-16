//! braint-api — client for talking to the daemon.
//!
//! Handles connection, newline-delimited JSON-RPC (NDJSON), and request/response.

pub mod client;
pub mod error;

pub use client::Client;
pub use error::{ClientError, Result};
