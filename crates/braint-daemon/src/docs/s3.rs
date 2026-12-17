//! S3-compatible Document Provider (`object_store`, AWS S3 / MinIO / Cloudflare R2) with local cache.

use crate::docs::{
    DocumentProvider, default_title_from_uri, extract_title_and_summary, infer_mime_type,
    sanitize_uri, sha256_hex,
};
use crate::{DaemonError, Result};
use async_trait::async_trait;
use braint_proto::DocumentMeta;
use braint_storage::StorageError;
use futures::TryStreamExt;
use object_store::aws::AmazonS3Builder;
use object_store::path::Path as ObjectPath;
use object_store::{ObjectStore, ObjectStoreExt, PutPayload};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;

/// Configuration for an S3/MinIO/R2 Document Provider.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct S3Config {
    #[serde(default)]
    pub id: Option<String>,
    pub bucket: String,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub endpoint: Option<String>,
    #[serde(default)]
    pub access_key_id: Option<String>,
    #[serde(default)]
    pub secret_access_key: Option<String>,
    #[serde(default)]
    pub allow_http: bool,
    #[serde(default)]
    pub prefix: Option<String>,
    #[serde(default)]
    pub cache_dir: Option<PathBuf>,
}

/// [`DocumentProvider`] backed by any `object_store::ObjectStore` with optional local disk cache.
#[derive(Clone)]
pub struct S3Provider {
    id: String,
    store: Arc<dyn ObjectStore>,
    key_prefix: String,
    cache_dir: Option<PathBuf>,
}

impl S3Provider {
    /// Construct from S3/MinIO/R2 configuration using `AmazonS3Builder`.
    pub fn from_config(cfg: &S3Config, default_cache_dir: Option<PathBuf>) -> Result<Self> {
        let mut builder = AmazonS3Builder::from_env().with_bucket_name(&cfg.bucket);
        if let Some(ref region) = cfg.region {
            builder = builder.with_region(region);
        }
        if let Some(ref endpoint) = cfg.endpoint {
            builder = builder.with_endpoint(endpoint);
        }
        if let Some(ref key) = cfg.access_key_id {
            builder = builder.with_access_key_id(key);
        }
        if let Some(ref secret) = cfg.secret_access_key {
            builder = builder.with_secret_access_key(secret);
        }
        if cfg.allow_http {
            builder = builder.with_allow_http(true);
        }

        let s3 = builder
            .build()
            .map_err(|e| DaemonError::Config(format!("invalid S3 config: {e}")))?;

        let id = cfg.id.clone().unwrap_or_else(|| "s3".to_string());
        let key_prefix = cfg
            .prefix
            .as_deref()
            .map(|p| p.trim_matches('/').to_string())
            .unwrap_or_default();
        let cache_dir = cfg.cache_dir.clone().or(default_cache_dir);

        Ok(Self {
            id,
            store: Arc::new(s3),
            key_prefix,
            cache_dir,
        })
    }

    /// Wrap an arbitrary `ObjectStore` (e.g., `InMemory` for tests or custom stores).
    pub fn from_object_store(
        id: impl Into<String>,
        store: Arc<dyn ObjectStore>,
        key_prefix: impl Into<String>,
        cache_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            id: id.into(),
            store,
            key_prefix: key_prefix.into().trim_matches('/').to_string(),
            cache_dir,
        }
    }

    fn object_path(&self, clean_uri: &str) -> ObjectPath {
        if self.key_prefix.is_empty() {
            ObjectPath::from(clean_uri)
        } else {
            ObjectPath::from(format!("{}/{clean_uri}", self.key_prefix))
        }
    }

    fn cache_path(&self, clean_uri: &str) -> Option<PathBuf> {
        self.cache_dir.as_ref().map(|dir| dir.join(clean_uri))
    }

    fn strip_prefix(&self, loc: &ObjectPath) -> String {
        let raw = loc.as_ref();
        if self.key_prefix.is_empty() {
            raw.to_string()
        } else {
            raw.strip_prefix(&format!("{}/", self.key_prefix))
                .unwrap_or(raw)
                .to_string()
        }
    }
}

#[async_trait]
impl DocumentProvider for S3Provider {
    fn id(&self) -> &str {
        &self.id
    }

    async fn put(&self, uri: &str, bytes: &[u8], mime: &str) -> Result<DocumentMeta> {
        let clean = sanitize_uri(uri)?;
        let obj_path = self.object_path(&clean);
        let hash = sha256_hex(bytes);
        let size_bytes = bytes.len() as u64;
        let title = extract_title_and_summary(&clean, mime, bytes).0;

        self.store
            .put(&obj_path, PutPayload::from(bytes.to_vec()))
            .await
            .map_err(|e| DaemonError::Document(format!("s3 put error: {e}")))?;

        if let Some(cache) = self.cache_path(&clean) {
            let data = bytes.to_vec();
            tokio::task::spawn_blocking(move || -> std::io::Result<()> {
                if let Some(parent) = cache.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&cache, &data)?;
                Ok(())
            })
            .await
            .map_err(|e| DaemonError::Document(format!("s3 cache write join failed: {e}")))??;
        }

        Ok(DocumentMeta {
            uri: clean,
            title,
            mime_type: mime.to_string(),
            size_bytes,
            content_hash: Some(hash),
        })
    }

    async fn get(&self, uri: &str) -> Result<Vec<u8>> {
        let clean = sanitize_uri(uri)?;

        // Check local cache first.
        if let Some(cache) = self.cache_path(&clean) {
            let cache_clone = cache.clone();
            if let Ok(Ok(cached)) =
                tokio::task::spawn_blocking(move || std::fs::read(&cache_clone)).await
            {
                return Ok(cached);
            }
        }

        let obj_path = self.object_path(&clean);
        let get_res = match self.store.get(&obj_path).await {
            Ok(r) => r,
            Err(object_store::Error::NotFound { .. }) => {
                return Err(DaemonError::Storage(StorageError::NotFound(format!(
                    "document '{clean}' not found in {}",
                    self.id
                ))));
            }
            Err(e) => return Err(DaemonError::Document(format!("s3 get error: {e}"))),
        };

        let bytes = get_res
            .bytes()
            .await
            .map_err(|e| DaemonError::Document(format!("s3 body read error: {e}")))?
            .to_vec();

        if let Some(cache) = self.cache_path(&clean) {
            let data = bytes.clone();
            let _ = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
                if let Some(parent) = cache.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&cache, &data)?;
                Ok(())
            })
            .await;
        }

        Ok(bytes)
    }

    async fn delete(&self, uri: &str) -> Result<()> {
        let clean = sanitize_uri(uri)?;
        let obj_path = self.object_path(&clean);
        match self.store.delete(&obj_path).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => {}
            Err(e) => return Err(DaemonError::Document(format!("s3 delete error: {e}"))),
        }

        if let Some(cache) = self.cache_path(&clean) {
            let _ = tokio::task::spawn_blocking(move || {
                if cache.exists() {
                    let _ = std::fs::remove_file(cache);
                }
            })
            .await;
        }
        Ok(())
    }

    async fn list(&self, prefix: &str) -> Result<Vec<DocumentMeta>> {
        let clean_prefix = if prefix.trim().is_empty() {
            String::new()
        } else {
            sanitize_uri(prefix)?
        };
        let full_prefix = if self.key_prefix.is_empty() && clean_prefix.is_empty() {
            None
        } else if self.key_prefix.is_empty() {
            Some(ObjectPath::from(clean_prefix))
        } else if clean_prefix.is_empty() {
            Some(ObjectPath::from(self.key_prefix.clone()))
        } else {
            Some(ObjectPath::from(format!(
                "{}/{clean_prefix}",
                self.key_prefix
            )))
        };

        let metas: Vec<object_store::ObjectMeta> = self
            .store
            .list(full_prefix.as_ref())
            .try_collect()
            .await
            .map_err(|e| DaemonError::Document(format!("s3 list error: {e}")))?;

        let mut out: Vec<DocumentMeta> = metas
            .into_iter()
            .map(|m| {
                let uri = self.strip_prefix(&m.location);
                let mime = infer_mime_type(&uri);
                DocumentMeta {
                    title: default_title_from_uri(&uri),
                    mime_type: mime,
                    size_bytes: m.size,
                    content_hash: m.e_tag,
                    uri,
                }
            })
            .collect();
        out.sort_by(|a, b| a.uri.cmp(&b.uri));
        Ok(out)
    }
}
