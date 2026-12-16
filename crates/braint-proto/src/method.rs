//! Transitional constants/enums shared with NDJSON plugin host & transitional TUI panels.

use serde::{Deserialize, Serialize};

/// JSON-RPC method used by `braintd` when invoking a subprocess plugin over NDJSON stdio.
pub const METHOD_PLUGIN_VERB: &str = "plugin.verb";

/// Coarse change kind used by transitional TUI panels (`ScratchPanel`, `TasksPanel`, `PoolPanel`, `WeekPanel`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryChange {
    Created,
    Updated,
    Deleted,
}
