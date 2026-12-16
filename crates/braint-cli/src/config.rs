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
}

/// Resolved CLI connection configuration.
#[derive(Debug, Clone)]
pub struct CliConfig {
    pub url: String,
    pub auth_token: Option<String>,
}

impl CliConfig {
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
