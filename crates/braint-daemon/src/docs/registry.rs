//! Multi-provider registry & MIME/glob routing rules.

use crate::docs::DocumentProvider;
use crate::{DaemonError, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

/// Rule routing documents to a named [`DocumentProvider`] by MIME prefix and/or URI glob.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocRouteRule {
    pub provider: String,
    #[serde(default)]
    pub mime_prefix: Option<String>,
    #[serde(default)]
    pub glob: Option<String>,
}

/// Registry holding one or more active [`DocumentProvider`]s and routing rules.
pub struct DocumentRegistry {
    providers: HashMap<String, Arc<dyn DocumentProvider>>,
    default_provider: String,
    routes: Vec<DocRouteRule>,
}

impl DocumentRegistry {
    /// Create a registry seeded with its required default provider.
    pub fn new(default_provider: Arc<dyn DocumentProvider>) -> Self {
        let default_id = default_provider.id().to_string();
        let mut providers = HashMap::new();
        providers.insert(default_id.clone(), default_provider);
        Self {
            providers,
            default_provider: default_id,
            routes: Vec::new(),
        }
    }

    /// Register an additional [`DocumentProvider`].
    pub fn register(&mut self, provider: Arc<dyn DocumentProvider>) {
        self.providers.insert(provider.id().to_string(), provider);
    }

    /// Configure ordered routing rules evaluated before falling back to the default provider.
    pub fn set_routes(&mut self, routes: Vec<DocRouteRule>) {
        self.routes = routes;
    }

    /// Fetch a registered provider by ID.
    pub fn get_provider(&self, id: &str) -> Result<Arc<dyn DocumentProvider>> {
        self.providers
            .get(id)
            .cloned()
            .ok_or_else(|| DaemonError::Document(format!("unknown document provider '{id}'")))
    }

    /// Resolve which provider owns `(uri, mime)`, respecting an optional explicit `--provider`.
    pub fn resolve_provider(
        &self,
        explicit: Option<&str>,
        uri: &str,
        mime: &str,
    ) -> Result<Arc<dyn DocumentProvider>> {
        if let Some(id) = explicit
            && !id.trim().is_empty()
        {
            return self.get_provider(id.trim());
        }

        for rule in &self.routes {
            if !self.providers.contains_key(&rule.provider) {
                continue;
            }
            let mime_ok = rule
                .mime_prefix
                .as_deref()
                .map(|pref| mime.starts_with(pref))
                .unwrap_or(true);
            let glob_ok = rule
                .glob
                .as_deref()
                .map(|pat| glob_match(pat, uri))
                .unwrap_or(true);
            if mime_ok && glob_ok && (rule.mime_prefix.is_some() || rule.glob.is_some()) {
                return self.get_provider(&rule.provider);
            }
        }

        self.get_provider(&self.default_provider)
    }

    /// Return all registered provider IDs in sorted order.
    pub fn provider_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.providers.keys().cloned().collect();
        ids.sort();
        ids
    }
}

/// Simple wildcard glob matcher supporting `*`, `**`, and `?` over `/` paths.
pub fn glob_match(pattern: &str, value: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let v: Vec<char> = value.chars().collect();
    glob_match_chars(&p, &v)
}

fn glob_match_chars(p: &[char], v: &[char]) -> bool {
    match (p.first(), v.first()) {
        (None, None) => true,
        (Some('*'), _) => {
            if p.get(1) == Some(&'*') {
                // `**` crosses `/` boundaries.
                let mut rest_p = &p[2..];
                if rest_p.first() == Some(&'/') && v.is_empty() {
                    rest_p = &rest_p[1..];
                }
                if glob_match_chars(&p[2..], v) || glob_match_chars(rest_p, v) {
                    return true;
                }
                !v.is_empty() && glob_match_chars(p, &v[1..])
            } else {
                // Single `*` matches anything except `/`.
                if glob_match_chars(&p[1..], v) {
                    return true;
                }
                matches!(v.first(), Some(&c) if c != '/') && glob_match_chars(p, &v[1..])
            }
        }
        (Some('?'), Some(_)) => glob_match_chars(&p[1..], &v[1..]),
        (Some(&pc), Some(&vc)) if pc == vc => glob_match_chars(&p[1..], &v[1..]),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_matches_extensions_and_subpaths() {
        assert!(glob_match("*.md", "spec.md"));
        assert!(!glob_match("*.md", "braint/spec.md"));
        assert!(glob_match("**/*.md", "braint/spec.md"));
        assert!(glob_match("**/*.md", "a/b/c.md"));
        assert!(glob_match("assets/**", "assets/images/logo.png"));
        assert!(!glob_match("assets/**", "docs/logo.png"));
    }
}
