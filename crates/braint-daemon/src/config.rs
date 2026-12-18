//! Daemon configuration — TOML config, env overrides, document provider config, persistent device ID.

use crate::docs::local_fs::LocalFsProvider;
use crate::docs::registry::{DocRouteRule, DocumentRegistry};
use crate::docs::s3::{S3Config, S3Provider};
use crate::{DaemonError, Result};
use braint_proto::DeviceId;
use directories::ProjectDirs;
use serde::Deserialize;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;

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
    /// Root directory for `local_fs` Document Provider (`<data_dir>/docs` by default).
    pub docs_dir: PathBuf,
    /// Whether to run the debounced `notify` watcher on `docs_dir`.
    pub watch_docs: bool,
    /// MIME/glob document routing rules evaluated in order.
    pub doc_routes: Vec<DocRouteRule>,
    /// Optional S3/MinIO/R2 Document Provider configuration.
    pub s3: Option<S3Config>,
    /// Directories to scan for plugin executables.
    pub plugin_dirs: Vec<PathBuf>,
    /// Multi-device peer sync configuration.
    pub sync: braint_sync::SyncConfig,
}

#[derive(Debug, Default, Deserialize)]
struct FileDocumentsConfig {
    local_dir: Option<PathBuf>,
    watch: Option<bool>,
    routes: Option<Vec<DocRouteRule>>,
    s3: Option<S3Config>,
}

#[derive(Debug, Default, Deserialize)]
struct FileConfig {
    bind: Option<String>,
    auth_token: Option<String>,
    timezone: Option<String>,
    data_dir: Option<PathBuf>,
    plugin_dirs: Option<Vec<PathBuf>>,
    documents: Option<FileDocumentsConfig>,
    #[serde(default)]
    sync: braint_sync::SyncConfig,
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
        let mut docs_dir_override: Option<PathBuf> = None;
        let mut watch_docs = true;
        let mut doc_routes = Vec::new();
        let mut s3: Option<S3Config> = None;
        let mut sync = braint_sync::SyncConfig::default();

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
            if let Some(docs_cfg) = parsed.documents {
                docs_dir_override = docs_cfg.local_dir;
                if let Some(w) = docs_cfg.watch {
                    watch_docs = w;
                }
                if let Some(routes) = docs_cfg.routes {
                    doc_routes = routes;
                }
                s3 = docs_cfg.s3;
            }
            sync = parsed.sync;
        }

        if let Ok(env_dir) = std::env::var("BRAINT_DATA_DIR")
            && !env_dir.trim().is_empty()
        {
            data_dir = PathBuf::from(env_dir);
        }
        if let Ok(env_docs_dir) = std::env::var("BRAINT_DOCS_DIR")
            && !env_docs_dir.trim().is_empty()
        {
            docs_dir_override = Some(PathBuf::from(env_docs_dir));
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

        let sync_token = std::env::var("BRAINT_SYNC_TOKEN")
            .ok()
            .filter(|t| !t.trim().is_empty());
        if let Ok(env_peers) = std::env::var("BRAINT_SYNC_PEERS")
            && !env_peers.trim().is_empty()
        {
            let mut peers = Vec::new();
            for (idx, raw_item) in env_peers.split(',').enumerate() {
                let item = raw_item.trim();
                if item.is_empty() {
                    continue;
                }
                let (name, url) = match item.split_once('=') {
                    Some((n, u)) => (n.trim().to_string(), u.trim().to_string()),
                    None => (format!("peer-{}", idx + 1), item.to_string()),
                };
                if name.is_empty() || url.is_empty() {
                    return Err(DaemonError::Config(format!(
                        "invalid BRAINT_SYNC_PEERS entry '{item}'; expected name=url"
                    )));
                }
                peers.push(braint_sync::PeerConfig {
                    name,
                    url,
                    auth_token: sync_token.clone(),
                    priority: 10,
                });
            }
            sync.peers = peers;
        } else if let Some(tok) = sync_token {
            for peer in &mut sync.peers {
                if peer.auth_token.is_none() {
                    peer.auth_token = Some(tok.clone());
                }
            }
        }

        let docs_dir = docs_dir_override.unwrap_or_else(|| data_dir.join("docs"));
        let cfg = Self {
            bind,
            auth_token,
            timezone,
            db_path: data_dir.join("braint.db"),
            device_id_path: data_dir.join("device_id"),
            docs_dir,
            watch_docs,
            doc_routes,
            s3,
            data_dir,
            plugin_dirs,
            sync,
        };
        cfg.validate()?;
        Ok(cfg)
    }

    /// Build a minimal loopback config rooted at `data_dir` (handy for tests/embedding).
    pub fn for_data_dir(data_dir: PathBuf) -> Self {
        Self {
            bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), DEFAULT_PORT),
            auth_token: None,
            timezone: None,
            db_path: data_dir.join("braint.db"),
            device_id_path: data_dir.join("device_id"),
            docs_dir: data_dir.join("docs"),
            watch_docs: false,
            doc_routes: Vec::new(),
            s3: None,
            data_dir,
            plugin_dirs: Vec::new(),
            sync: braint_sync::SyncConfig::default(),
        }
    }

    /// Build the active [`DocumentRegistry`] from configured providers and routes.
    pub fn build_doc_registry(&self) -> Result<DocumentRegistry> {
        let local = Arc::new(LocalFsProvider::new("local_fs", self.docs_dir.clone()));
        let mut reg = DocumentRegistry::new(local);
        if let Some(ref s3_cfg) = self.s3 {
            let cache_dir = Some(
                self.data_dir
                    .join("doc_cache")
                    .join(s3_cfg.id.as_deref().unwrap_or("s3")),
            );
            let s3_prov = S3Provider::from_config(s3_cfg, cache_dir)?;
            reg.register(Arc::new(s3_prov));
        }
        if !self.doc_routes.is_empty() {
            reg.set_routes(self.doc_routes.clone());
        }
        Ok(reg)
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
