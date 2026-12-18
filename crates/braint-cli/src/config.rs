//! CLI configuration & local focus project state.

use crate::error::{CliError, Result};
use directories::ProjectDirs;
use serde::Deserialize;
use std::path::PathBuf;

pub const DEFAULT_DAEMON_URL: &str = "http://127.0.0.1:7432";

#[derive(Debug, Default, Deserialize)]
struct CliFileConfig {
    url: Option<String>,
    bind: Option<String>,
    auth_token: Option<String>,
    #[serde(default)]
    tui: TuiConfig,
}

/// TUI appearance & keybinding overrides loaded from `[tui]` in `config.toml`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct TuiConfig {
    pub theme: String,
    pub effects: bool,
    pub keybinds: TuiKeybindsConfig,
}

impl Default for TuiConfig {
    fn default() -> Self {
        Self {
            theme: "violet".to_string(),
            effects: true,
            keybinds: TuiKeybindsConfig::default(),
        }
    }
}

/// Configurable keybindings loaded from `[tui.keybinds]` in `config.toml`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct TuiKeybindsConfig {
    pub quit: String,
    pub help: String,
    pub capture: String,
    pub triage: String,
    pub focus: String,
    pub week: String,
    pub review: String,
    pub search: String,
    pub tag_filter: String,
    pub command: String,
    pub done: String,
    pub cancel: String,
    pub block: String,
    pub doing: String,
    pub delete: String,
    pub tag_add: String,
    pub link: String,
    pub select: String,
    pub next_pane: String,
    pub prev_pane: String,
    pub tab_tasks: String,
    #[serde(alias = "tab_scratch", alias = "tab_ideas")]
    pub tab_notes: String,
    pub tab_docs: String,
    pub activity: String,
    pub cycle_scope: String,
}

impl Default for TuiKeybindsConfig {
    fn default() -> Self {
        Self {
            quit: "q".to_string(),
            help: "?".to_string(),
            capture: "n".to_string(),
            triage: "T".to_string(),
            focus: "f".to_string(),
            week: "W".to_string(),
            review: "R".to_string(),
            search: "/".to_string(),
            tag_filter: "#".to_string(),
            command: ":".to_string(),
            done: "d".to_string(),
            cancel: "x".to_string(),
            block: "b".to_string(),
            doing: "o".to_string(),
            delete: "D".to_string(),
            tag_add: "+".to_string(),
            link: "L".to_string(),
            select: "Space".to_string(),
            next_pane: "Tab".to_string(),
            prev_pane: "BackTab".to_string(),
            tab_tasks: "1".to_string(),
            tab_notes: "2".to_string(),
            tab_docs: "3".to_string(),
            activity: "A".to_string(),
            cycle_scope: "S".to_string(),
        }
    }
}

/// Resolved CLI connection configuration.
#[derive(Debug, Clone)]
pub struct CliConfig {
    pub url: String,
    pub auth_token: Option<String>,
}

impl CliConfig {
    /// Load TUI preferences and keybind overrides from `config.toml` (falling back to defaults).
    pub fn load_tui_config() -> TuiConfig {
        load_file_config().tui
    }

    /// Resolve URL & bearer token (`CLI flags > env vars > config.toml > defaults`).
    pub fn resolve(cli_url: Option<&str>, cli_token: Option<&str>) -> Self {
        let file_cfg = load_file_config();

        let url = cli_url
            .map(str::to_string)
            .or_else(|| {
                file_cfg.url.filter(|s| !s.trim().is_empty()).or_else(|| {
                    file_cfg
                        .bind
                        .filter(|s| !s.trim().is_empty())
                        .map(|b| format!("http://{b}"))
                })
            })
            .unwrap_or_else(|| DEFAULT_DAEMON_URL.to_string());

        let auth_token = cli_token
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .or_else(|| file_cfg.auth_token.filter(|s| !s.trim().is_empty()));

        Self { url, auth_token }
    }
}

fn project_dirs() -> Option<ProjectDirs> {
    ProjectDirs::from("", "", "braint")
}

fn load_file_config() -> CliFileConfig {
    let Some(path) = project_dirs().map(|d| d.config_dir().join("config.toml")) else {
        return CliFileConfig::default();
    };
    if !path.exists() {
        return CliFileConfig::default();
    }
    let Ok(raw) = std::fs::read_to_string(path) else {
        return CliFileConfig::default();
    };
    toml::from_str(&raw).unwrap_or_default()
}

/// Parse `[tui]` configuration directly from a TOML string (used by loader & tests).
pub fn parse_tui_config(raw: &str) -> TuiConfig {
    toml::from_str::<CliFileConfig>(raw)
        .map(|c| c.tui)
        .unwrap_or_default()
}

fn focus_file_path() -> Result<PathBuf> {
    let dirs = project_dirs().ok_or_else(|| {
        CliError::InvalidInput("cannot determine XDG state/config directory".into())
    })?;
    let base = dirs.state_dir().unwrap_or_else(|| dirs.config_dir());
    Ok(base.join("focus"))
}

/// Read the currently focused project name (if any).
pub fn read_focus() -> Option<String> {
    let path = focus_file_path().ok()?;
    if !path.exists() {
        return None;
    }
    let raw = std::fs::read_to_string(path).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Persist or clear the focused project name.
pub fn write_focus(project: Option<&str>) -> Result<()> {
    let path = focus_file_path()?;
    match project {
        Some(name) => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&path, format!("{name}\n"))?;
        }
        None => {
            if path.exists() {
                std::fs::remove_file(&path)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_tui_config_defaults_when_empty() {
        let cfg = parse_tui_config("");
        assert_eq!(cfg.theme, "violet");
        assert!(cfg.effects);
        assert_eq!(cfg.keybinds.capture, "n");
        assert_eq!(cfg.keybinds.select, "Space");
        assert_eq!(cfg.keybinds.next_pane, "Tab");
    }

    #[test]
    fn parse_tui_config_partial_override() {
        let raw = r#"
url = "http://127.0.0.1:7432"

[tui]
theme = "nord"
effects = false

[tui.keybinds]
capture = "c"
quit = "Ctrl+q"
"#;
        let cfg = parse_tui_config(raw);
        assert_eq!(cfg.theme, "nord");
        assert!(!cfg.effects);
        assert_eq!(cfg.keybinds.capture, "c");
        assert_eq!(cfg.keybinds.quit, "Ctrl+q");
        assert_eq!(cfg.keybinds.triage, "T");
        assert_eq!(cfg.keybinds.tab_docs, "3");
    }
}
