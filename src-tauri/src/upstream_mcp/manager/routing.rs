use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use serde_json::Value;

use crate::secret::SecretStore;
use crate::settings::AppSettings;

use super::super::client::ResolvedUpstreamSecrets;
use super::super::model::{
    env_secret_item_id, header_secret_item_id, CachedUpstreamCatalog, UpstreamExposeMode,
    UpstreamMcpConfig, UpstreamServerConfig, UpstreamTransportConfig,
    UPSTREAM_BEARER_SECRETS_SCOPE, UPSTREAM_ENV_SECRETS_SCOPE, UPSTREAM_HEADER_SECRETS_SCOPE,
};
use super::super::naming::{
    build_exposed_tool_definition, compute_exposed_tool_name, compute_proxy_facade_tool_name,
    reserved_builtin_tool_names,
};
use super::super::proxy_tools::{
    build_server_proxy_facade_tool_definition, is_proxy_meta_tool, proxy_meta_tool_definitions_for,
    ProxyServerSummary,
};
use super::{effective_settings, UpstreamHub};

const MAX_FACADE_SAMPLE_TOOLS: usize = 5;

#[derive(Debug, Clone)]
pub struct DirectToolRoute {
    pub server_id: String,
    pub alias: String,
    pub server_name: String,
    pub original_tool_name: String,
}

#[derive(Debug, Clone)]
pub struct FacadeToolRoute {
    pub server_id: String,
    pub alias: String,
    pub server_name: String,
    pub facade_name: String,
}

pub(super) struct CachedDirectIndex {
    config_hash: u64,
    catalog_revision: u64,
    pub(super) tools: Arc<Vec<Value>>,
    pub(super) route_map: Arc<HashMap<String, DirectToolRoute>>,
    pub(super) facade_tools: Arc<Vec<Value>>,
    pub(super) facade_map: Arc<HashMap<String, FacadeToolRoute>>,
    pub(super) facade_by_server_id: Arc<HashMap<String, String>>,
    pub(super) proxy_summaries: Arc<Vec<ProxyServerSummary>>,
    pub(super) has_proxy: bool,
}

impl UpstreamHub {
    pub(super) fn cached_direct_index(&self, cfg: &UpstreamMcpConfig) -> Arc<CachedDirectIndex> {
        self.ensure_catalog_loaded();
        let config_hash = direct_index_config_hash(cfg);
        let catalog_revision = self.catalog_revision.load(Ordering::Acquire);
        if let Some(cached) = self
            .direct_index_cache
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            if cached.config_hash == config_hash && cached.catalog_revision == catalog_revision {
                return Arc::clone(cached);
            }
        }
        let catalogs = self.catalogs.read().unwrap_or_else(|e| e.into_inner());
        let built = Arc::new(build_direct_index(
            cfg,
            &catalogs,
            config_hash,
            catalog_revision,
        ));
        *self
            .direct_index_cache
            .write()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&built));
        built
    }

    /// Build the aggregated tools to append to Global MCP `tools/list`.
    /// Fast, non-blocking read from cached catalogs so `tools/list` never stalls on cold-starting stdio processes.
    pub fn exposed_tool_definitions(&self, settings_override: Option<&AppSettings>) -> Vec<Value> {
        let settings = effective_settings(settings_override);
        let cfg = &settings.upstream_mcp;
        if !cfg.enabled {
            return Vec::new();
        }
        let index = self.cached_direct_index(cfg);
        let mut out = (*index.tools).clone();
        out.extend((*index.facade_tools).iter().cloned());
        if index.has_proxy || cfg.always_expose_proxy_tools {
            out.extend(proxy_meta_tool_definitions_for(&index.proxy_summaries));
        }
        out
    }

    /// Resolve a `direct`-mode (or proxy pinned-direct) exposed tool name back to its upstream server and exact original tool name.
    pub fn resolve_direct_tool(
        &self,
        exposed_name: &str,
        settings_override: Option<&AppSettings>,
    ) -> Option<DirectToolRoute> {
        let settings = effective_settings(settings_override);
        let cfg = &settings.upstream_mcp;
        if !cfg.enabled {
            return None;
        }
        let index = self.cached_direct_index(cfg);
        index.route_map.get(exposed_name).cloned()
    }

    /// Resolve a per-server proxy facade tool name (`{alias}__mcp`) back to its upstream server.
    pub fn resolve_facade_tool(
        &self,
        tool_name: &str,
        settings_override: Option<&AppSettings>,
    ) -> Option<FacadeToolRoute> {
        let settings = effective_settings(settings_override);
        let cfg = &settings.upstream_mcp;
        if !cfg.enabled {
            return None;
        }
        let index = self.cached_direct_index(cfg);
        index.facade_map.get(tool_name).cloned()
    }

    pub fn is_upstream_tool_name(
        &self,
        tool_name: &str,
        settings_override: Option<&AppSettings>,
    ) -> bool {
        if is_proxy_meta_tool(tool_name) {
            return true;
        }
        let settings = effective_settings(settings_override);
        let cfg = &settings.upstream_mcp;
        if !cfg.enabled {
            return false;
        }
        let index = self.cached_direct_index(cfg);
        index.facade_map.contains_key(tool_name) || index.route_map.contains_key(tool_name)
    }
}

fn direct_index_config_hash(cfg: &UpstreamMcpConfig) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    cfg.enabled.hash(&mut hasher);
    cfg.expose_per_server_proxy_tools.hash(&mut hasher);
    cfg.servers.len().hash(&mut hasher);
    for srv in &cfg.servers {
        srv.id.hash(&mut hasher);
        srv.alias.hash(&mut hasher);
        srv.name.hash(&mut hasher);
        srv.description.hash(&mut hasher);
        srv.enabled.hash(&mut hasher);
        matches!(srv.expose_mode, UpstreamExposeMode::Direct).hash(&mut hasher);
        srv.disabled_tools.hash(&mut hasher);
        srv.pinned_direct_tools.hash(&mut hasher);
    }
    hasher.finish()
}

fn build_direct_index(
    cfg: &UpstreamMcpConfig,
    catalogs: &HashMap<String, CachedUpstreamCatalog>,
    config_hash: u64,
    catalog_revision: u64,
) -> CachedDirectIndex {
    let mut occupied = reserved_builtin_tool_names();
    let mut tools = Vec::new();
    let mut route_map = HashMap::new();
    let mut facade_tools = Vec::new();
    let mut facade_map = HashMap::new();
    let mut facade_by_server_id = HashMap::new();
    let mut proxy_summaries = Vec::new();
    let mut has_proxy = false;

    // Pass 1: Reserve per-server proxy facade tool names first so an upstream tool literally
    // named `mcp` can never shadow `{alias}__mcp`.
    for srv in &cfg.servers {
        if !srv.enabled || srv.expose_mode != UpstreamExposeMode::Proxy {
            continue;
        }
        has_proxy = true;
        let facade_name = if cfg.expose_per_server_proxy_tools {
            let name = compute_proxy_facade_tool_name(&srv.alias, &occupied);
            occupied.insert(name.clone());
            facade_by_server_id.insert(srv.id.clone(), name.clone());
            facade_map.insert(
                name.clone(),
                FacadeToolRoute {
                    server_id: srv.id.clone(),
                    alias: srv.alias.clone(),
                    server_name: srv.name.clone(),
                    facade_name: name.clone(),
                },
            );
            Some(name)
        } else {
            None
        };

        let cached = catalogs.get(&srv.id);
        let mut enabled_count = 0usize;
        let mut pinned_count = 0usize;
        let mut sample_tools = Vec::new();
        if let Some(cat) = cached {
            for tool in &cat.tools {
                if srv.is_tool_disabled(&tool.name) {
                    continue;
                }
                enabled_count += 1;
                if srv.is_tool_pinned_direct(&tool.name) {
                    pinned_count += 1;
                }
                if sample_tools.len() < MAX_FACADE_SAMPLE_TOOLS {
                    sample_tools.push(tool.name.clone());
                }
            }
        }
        let summary = ProxyServerSummary {
            alias: srv.alias.clone(),
            name: srv.name.clone(),
            description: srv.description.clone(),
            tool_count: enabled_count,
            pinned_direct_count: pinned_count,
            synced: cached.is_some(),
            facade_tool_name: facade_name.clone(),
            sample_tools,
        };
        if let Some(ref name) = facade_name {
            facade_tools.push(build_server_proxy_facade_tool_definition(name, &summary));
        }
        proxy_summaries.push(summary);
    }

    // Pass 2: Build direct-mode tools AND pinned-direct tools for proxy-mode servers.
    for srv in &cfg.servers {
        if !srv.enabled {
            continue;
        }
        let Some(catalog) = catalogs.get(&srv.id) else {
            continue;
        };
        let is_direct_server = srv.expose_mode == UpstreamExposeMode::Direct;
        if !is_direct_server && srv.pinned_direct_tools.is_empty() {
            continue;
        }
        for tool in &catalog.tools {
            if srv.is_tool_disabled(&tool.name) {
                continue;
            }
            if !is_direct_server && !srv.is_tool_pinned_direct(&tool.name) {
                continue;
            }
            let exposed = compute_exposed_tool_name(&srv.alias, &tool.name, &occupied);
            occupied.insert(exposed.clone());
            tools.push(build_exposed_tool_definition(&exposed, srv, tool));
            route_map.insert(
                exposed,
                DirectToolRoute {
                    server_id: srv.id.clone(),
                    alias: srv.alias.clone(),
                    server_name: srv.name.clone(),
                    original_tool_name: tool.name.clone(),
                },
            );
        }
    }

    CachedDirectIndex {
        config_hash,
        catalog_revision,
        tools: Arc::new(tools),
        route_map: Arc::new(route_map),
        facade_tools: Arc::new(facade_tools),
        facade_map: Arc::new(facade_map),
        facade_by_server_id: Arc::new(facade_by_server_id),
        proxy_summaries: Arc::new(proxy_summaries),
        has_proxy,
    }
}

pub(super) fn resolve_secrets_for_server(
    server: &UpstreamServerConfig,
    settings: &AppSettings,
) -> ResolvedUpstreamSecrets {
    let mut env = BTreeMap::new();
    let mut headers = BTreeMap::new();
    let mut bearer_token = None;

    let read_secret = |scope: &str, item_id: &str| -> Option<String> {
        settings
            .app_secrets
            .get(scope)
            .and_then(|map| map.get(item_id))
            .filter(|v| !v.is_empty())
            .cloned()
            .or_else(|| SecretStore::get_app(scope, item_id).ok().flatten())
    };

    match &server.transport {
        UpstreamTransportConfig::Stdio {
            secret_env_keys, ..
        } => {
            for key in secret_env_keys {
                if let Some(val) = read_secret(
                    UPSTREAM_ENV_SECRETS_SCOPE,
                    &env_secret_item_id(&server.id, key),
                ) {
                    env.insert(key.clone(), val);
                }
            }
        }
        UpstreamTransportConfig::StreamableHttp {
            secret_header_keys,
            has_bearer_token,
            ..
        }
        | UpstreamTransportConfig::Sse {
            secret_header_keys,
            has_bearer_token,
            ..
        } => {
            for key in secret_header_keys {
                if let Some(val) = read_secret(
                    UPSTREAM_HEADER_SECRETS_SCOPE,
                    &header_secret_item_id(&server.id, key),
                ) {
                    headers.insert(key.clone(), val);
                }
            }
            if *has_bearer_token {
                bearer_token = read_secret(UPSTREAM_BEARER_SECRETS_SCOPE, &server.id);
            }
        }
    }

    ResolvedUpstreamSecrets {
        env,
        headers,
        bearer_token,
    }
}

pub(super) fn server_config_fingerprint(
    server: &UpstreamServerConfig,
    settings: &AppSettings,
) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(serde_json::to_vec(&server.transport).unwrap_or_default());
    let secrets = resolve_secrets_for_server(server, settings);
    for (k, v) in secrets.env {
        hasher.update(k.as_bytes());
        hasher.update(b"=");
        hasher.update(v.as_bytes());
        hasher.update(b"\0");
    }
    for (k, v) in secrets.headers {
        hasher.update(k.as_bytes());
        hasher.update(b":");
        hasher.update(v.as_bytes());
        hasher.update(b"\0");
    }
    if let Some(tok) = secrets.bearer_token {
        hasher.update(tok.as_bytes());
    }
    hasher.update(settings.proxy.mode.as_bytes());
    hasher.update(settings.proxy.url.as_bytes());
    crate::util::hash::encode_hex_lower(&hasher.finalize())
}
