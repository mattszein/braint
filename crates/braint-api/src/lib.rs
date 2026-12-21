//! `braint-api` — typed async HTTP and WebSocket client for `braintd`.

pub mod client;
pub mod error;

pub use client::{BraintClient, EventStream, StatusEventStream, WsStreamItem};
pub use error::{ApiError, Result};
