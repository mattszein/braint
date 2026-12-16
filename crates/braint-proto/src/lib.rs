//! braint-proto — wire types and protocol contracts.
//!
//! This crate contains everything that crosses a crate boundary.
//! No logic, no I/O, no async.

pub mod api;
pub mod document;
pub mod entry;
pub mod error_codes;
pub mod hlc;
pub mod jsonrpc;
pub mod method;
pub mod plugin;
pub mod sync;

pub use api::*;
pub use document::*;
pub use entry::*;
pub use error_codes::*;
pub use hlc::*;
pub use jsonrpc::*;
pub use method::*;
pub use plugin::{
    PluginEntryDraft, PluginEntryPatch, PluginManifest, PluginVerbRequest, PluginVerbResponse,
    VerbManifest,
};
pub use sync::*;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
