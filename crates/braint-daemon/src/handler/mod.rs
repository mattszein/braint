//! Request dispatch — method name to handler module.
//!
//! Each public module exposes free async functions that accept `&DaemonState`.

pub mod confirm;
pub mod crud;
pub mod ingest;
pub mod link;
pub mod list;
pub mod mutate;
pub mod subscribe;
