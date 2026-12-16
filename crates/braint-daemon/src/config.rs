//! Daemon configuration — TOML config, env overrides, bind/token validation, persistent device ID.

use crate::{DaemonError, Result};
use braint_proto::DeviceId;
use directories::ProjectDirs;
use serde::Deserialize;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

pub const DEFAULT_PORT: u16 = 7432;

/// All runtime configuration for the daemon process.
#[derive(Debug, Clone)]
pub struct DaemonConfig {
    /// HTTP/WS socket bind address (default `127.0.0.1:7432`).
    pub bind: SocketAddr,
    /// Optional bearer auth token (required for non-loopback binds).
    pub auth_token: Option<String>,
    /// Optional IANA timezone string (e.g. `America/Argentina/Buenos_Aires`).
    pub timezone: Option<String>,
    /// Base data directory (XDG data home / braint).
    pub data_dir: PathBuf,
    /// Path to the SQLite database file.
    pub db_path: PathBuf,
    /// Path where the persistent device UUID is stored.
    pub device_id_path: PathBuf,
    /// Directories to scan for plugin executables.
    pub plugin_dirs: Vec<PathBuf>,
}

#[derive(Debug, Default, Deserialize)]
struct FileConfig {
    bind: Option<String>,
    auth_token: Option<String>,
    timezone: Option<String>,
    data_dir: Option<PathBuf>,
    plugin_dirs: Option<Vec<PathBuf>>,
}

impl DaemonConfig {
    /// Build configuration from XDG `config.toml` (if present) layered with env vars.
    pub fn from_env_and_file() -> Result<Self> {
        let dirs = ProjectDirs::from("", "", "braint");

        let default_data_dir = dirs
            .as_ref()
            .map(|d| d.data_dir().to_path_buf())
            .unwrap_or_else(|| std::env::temp_dir().join("braint"));

        let mut bind = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), DEFAULT_PORT);
        let mut auth_token: Option<String> = None;
        let mut timezone: Option<String> = None;
        let mut data_dir = default_data_dir;
        let mut plugin_dirs = Vec::new();

        if let Some(config_path) = dirs.as_ref().map(|d| d.config_dir().join("config.toml"))
            && config_path.exists()
        {
            let raw = std::fs::read_to_string(&config_path)?;
            let parsed: FileConfig = toml::from_str(&raw).map_err(|e| {
                DaemonError::Config(format!("invalid config at {}: {e}", config_path.display()))
            })?;
            if let Some(b) = parsed.bind {
                bind = b
                    .parse()
                    .map_err(|e| DaemonError::Config(format!("invalid bind address '{b}': {e}")))?;
            }
            if let Some(tok) = parsed.auth_token
                && !tok.trim().is_empty()
            {
                auth_token = Some(tok);
            }
            if let Some(tz) = parsed.timezone
                && !tz.trim().is_empty()
            {
                timezone = Some(tz);
            }
            if let Some(dir) = parsed.data_dir {
                data_dir = dir;
            }
            if let Some(pdirs) = parsed.plugin_dirs {
                plugin_dirs = pdirs;
            }
        }

        if let Ok(env_dir) = std::env::var("BRAINT_DATA_DIR")
            && !env_dir.trim().is_empty()
        {
            data_dir = PathBuf::from(env_dir);
        }
        if let Ok(env_bind) = std::env::var("BRAINT_BIND")
            && !env_bind.trim().is_empty()
        {
            bind = env_bind.parse().map_err(|e| {
                DaemonError::Config(format!("invalid BRAINT_BIND '{env_bind}': {e}"))
            })?;
        }
        if let Ok(env_tok) = std::env::var("BRAINT_AUTH_TOKEN") {
            auth_token = if env_tok.trim().is_empty() {
                None
            } else {
                Some(env_tok)
            };
        }
        if let Ok(env_tz) = std::env::var("BRAINT_TZ")
            && !env_tz.trim().is_empty()
        {
            timezone = Some(env_tz);
        }

        let cfg = Self {
            bind,
            auth_token,
            timezone,
            db_path: data_dir.join("braint.db"),
            device_id_path: data_dir.join("device_id"),
            data_dir,
            plugin_dirs,
        };
        cfg.validate()?;
        Ok(cfg)
    }

    /// Validate security and timezone settings at startup.
    pub fn validate(&self) -> Result<()> {
        if !self.bind.ip().is_loopback()
            && self
                .auth_token
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
        {
            return Err(DaemonError::Config(format!(
                "auth_token is required when binding to non-loopback address {}",
                self.bind
            )));
        }

        if let Some(ref tz) = self.timezone {
            tz.parse::<chrono_tz::Tz>()
                .map_err(|e| DaemonError::Config(format!("invalid timezone '{tz}': {e}")))?;
        }

        Ok(())
    }
}

/// Load or generate a persistent [`DeviceId`].
///
/// Reads the UUID from `path`; generates and writes a fresh UUIDv7 if the file is absent.
pub fn load_or_create_device_id(path: &Path) -> Result<DeviceId> {
    if path.exists() {
        let s = std::fs::read_to_string(path)?;
        let uuid = uuid::Uuid::parse_str(s.trim())
            .map_err(|e| DaemonError::Config(format!("invalid device id: {e}")))?;
        Ok(DeviceId(uuid))
    } else {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let id = DeviceId::generate();
        std::fs::write(path, id.0.to_string())?;
        Ok(id)
    }
}
