//! braint-proto — wire types and protocol contracts.
//!
//! This crate contains everything that crosses a crate boundary.
//! `framing` provides a pure header codec and synchronous `std::io` framing,
//! with optional `tokio` async framing gated behind the `async` feature.

pub mod entry;
pub mod error_codes;
pub mod framing;
pub mod jsonrpc;
pub mod method;
pub mod plugin;

pub use entry::*;
pub use error_codes::*;
pub use jsonrpc::*;
pub use method::*;
pub use plugin::{PluginManifest, PluginVerbRequest, PluginVerbResponse, VerbManifest};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
