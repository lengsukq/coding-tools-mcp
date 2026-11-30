use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock as StdRwLock};

use crate::settings::AppSettings;

use super::model::{
    clamp_direct_tools_warning_threshold, detect_self_loop, validate_http_url,
    CachedUpstreamCatalog, SelfLoopContext, UpstreamCatalogCacheFile, UpstreamExposeMode,
    UpstreamMcpOverviewDto, UpstreamServerConfig, UpstreamServerOverviewDto, UpstreamToolItemDto,
    UpstreamTransportConfig,
};
use super::naming::{compute_exposed_tool_name, normalize_alias, reserved_builtin_tool_names};
use super::proxy_tools::proxy_meta_tool_definitions;

mod pool;
mod proxy;
mod routing;

pub use pool::terminate_all_managed_children_sync;
pub use routing::{DirectToolRoute, FacadeToolRoute};

use pool::UpstreamServerSlot;
use routing::CachedDirectIndex;

pub struct UpstreamCallOutcome {
    pub result: serde_json::Value,
    pub execution_host: String,
}

enum CachePersistence {
    DefaultDisk,
    #[cfg(test)]
    InMemoryOnly,
}

pub struct UpstreamHub {
    persistence: CachePersistence,
    catalog_loaded: AtomicBool,
    catalog_revision: AtomicU64,
    tools_revision_tx: tokio::sync::watch::Sender<u64>,
    catalogs: StdRwLock<HashMap<String, CachedUpstreamCatalog>>,
    direct_index_cache: StdRwLock<Option<Arc<CachedDirectIndex>>>,
    slots: StdRwLock<HashMap<String, Arc<UpstreamServerSlot>>>,
}

impl Default for UpstreamHub {
    fn default() -> Self {
        Self::new()
    }
}

impl UpstreamHub {
    pub fn new() -> Self {
        let (tools_revision_tx, _) = tokio::sync::watch::channel(0u64);
        Self {
            persistence: CachePersistence::DefaultDisk,
            catalog_loaded: AtomicBool::new(false),
            catalog_revision: AtomicU64::new(0),
            tools_revision_tx,
            catalogs: StdRwLock::new(HashMap::new()),
            direct_index_cache: StdRwLock::new(None),
            slots: StdRwLock::new(HashMap::new()),
        }
    }

    #[cfg(test)]
    pub fn new_in_memory() -> Self {
        let (tools_revision_tx, _) = tokio::sync::watch::channel(0u64);
        Self {
            persistence: CachePersistence::InMemoryOnly,
            catalog_loaded: AtomicBool::new(true),
            catalog_revision: AtomicU64::new(0),
            tools_revision_tx,
            catalogs: StdRwLock::new(HashMap::new()),
            direct_index_cache: StdRwLock::new(None),
            slots: StdRwLock::new(HashMap::new()),
        }
    }

    /// Subscribe to real-time tool-surface revisions (`notifications/tools/list_changed`).
    pub fn subscribe_tools_revision(&self) -> tokio::sync::watch::Receiver<u64> {
        self.tools_revision_tx.subscribe()
    }

    /// Signal downstream MCP clients that the exposed tool list or descriptions changed.
    pub fn notify_tools_changed(&self) {
        self.tools_revision_tx
            .send_modify(|rev| *rev = rev.wrapping_add(1));
    }

    pub(super) fn bump_catalog_revision(&self) {
        self.catalog_revision.fetch_add(1, Ordering::AcqRel);
        *self
            .direct_index_cache
            .write()
            .unwrap_or_else(|e| e.into_inner()) = None;
        self.notify_tools_changed();
    }

    pub(super) fn ensure_catalog_loaded(&self) {
        if self.catalog_loaded.load(Ordering::Acquire) {
            return;
        }
        let path = match &self.persistence {
            #[cfg(test)]
            CachePersistence::InMemoryOnly => {
                self.catalog_loaded.store(true, Ordering::Release);
                return;
            }
            CachePersistence::DefaultDisk => UpstreamCatalogCacheFile::default_path().ok(),
        };
        let loaded = path
            .as_deref()
            .map(UpstreamCatalogCacheFile::load_at)
            .unwrap_or_default();
        let mut guard = self.catalogs.write().unwrap_or_else(|e| e.into_inner());
        let mut loaded_any = false;
        if !self.catalog_loaded.swap(true, Ordering::AcqRel) {
            for (k, v) in loaded.catalogs {
                guard.entry(k).or_insert(v);
                loaded_any = true;
            }
        }
        drop(guard);
        if loaded_any {
            self.bump_catalog_revision();
        }
    }

    pub(super) fn persist_catalog_best_effort(&self) {
        let path = match &self.persistence {
            #[cfg(test)]
            CachePersistence::InMemoryOnly => return,
            CachePersistence::DefaultDisk => match UpstreamCatalogCacheFile::default_path() {
                Ok(p) => p,
                Err(_) => return,
            },
        };
        let snapshot = UpstreamCatalogCacheFile {
            version: 1,
            catalogs: self
                .catalogs
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        };
        if let Err(err) = snapshot.save_at(&path) {
            eprintln!("[upstream-mcp] failed to persist catalog cache: {err}");
        }
    }

    pub fn seed_catalog_cache(&self, server_id: &str, catalog: CachedUpstreamCatalog) {
        self.ensure_catalog_loaded();
        self.catalogs
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(server_id.to_string(), catalog);
        self.bump_catalog_revision();
        self.persist_catalog_best_effort();
    }

    pub(super) fn remove_catalog_cache(&self, server_id: &str) {
        self.ensure_catalog_loaded();
        let removed = self
            .catalogs
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(server_id)
            .is_some();
        if removed {
            self.bump_catalog_revision();
            self.persist_catalog_best_effort();
        }
    }

    fn slot_for(&self, server_id: &str) -> Arc<UpstreamServerSlot> {
        {
            let guard = self.slots.read().unwrap_or_else(|e| e.into_inner());
            if let Some(slot) = guard.get(server_id) {
                return Arc::clone(slot);
            }
        }
        let mut guard = self.slots.write().unwrap_or_else(|e| e.into_inner());
        Arc::clone(
            guard
                .entry(server_id.to_string())
                .or_insert_with(|| Arc::new(UpstreamServerSlot::new())),
        )
    }

    /// Compact summary of mounted external MCP servers for `initialize.instructions`.
    pub fn initialize_upstream_summary(
        &self,
        settings_override: Option<&AppSettings>,
    ) -> Option<String> {
        let settings = effective_settings(settings_override);
        let cfg = &settings.upstream_mcp;
        if !cfg.enabled {
            return None;
        }
        let enabled_servers: Vec<&UpstreamServerConfig> =
            cfg.servers.iter().filter(|s| s.enabled).collect();
        if enabled_servers.is_empty() {
            return None;
        }
        self.ensure_catalog_loaded();
        let index = self.cached_direct_index(cfg);
        let catalogs = self.catalogs.read().unwrap_or_else(|e| e.into_inner());

        let mut has_direct_tools = false;
        let mut has_proxy_servers = false;
        let mut entries = Vec::new();
        for srv in enabled_servers.iter().take(12) {
            let cached = catalogs.get(&srv.id);
            let enabled_tools = cached
                .map(|c| {
                    c.tools
                        .iter()
                        .filter(|t| !srv.is_tool_disabled(&t.name))
                        .count()
                })
                .unwrap_or(0);
            let mode_desc = match srv.expose_mode {
                UpstreamExposeMode::Direct => {
                    has_direct_tools = true;
                    if cached.is_some() {
                        format!("direct, {enabled_tools} tools as `{}__*`", srv.alias)
                    } else {
                        format!("direct as `{}__*`", srv.alias)
                    }
                }
                UpstreamExposeMode::Proxy => {
                    has_proxy_servers = true;
                    let pinned = cached
                        .map(|c| {
                            c.tools
                                .iter()
                                .filter(|t| {
                                    !srv.is_tool_disabled(&t.name)
                                        && srv.is_tool_pinned_direct(&t.name)
                                })
                                .count()
                        })
                        .unwrap_or(0);
                    if pinned > 0 {
                        has_direct_tools = true;
                    }
                    let via = index
                        .facade_by_server_id
                        .get(&srv.id)
                        .map(|f| format!("via `{f}` or `mcp_upstream_*`"))
                        .unwrap_or_else(|| "via `mcp_upstream_*`".to_string());
                    if cached.is_some() && pinned > 0 {
                        format!("proxy, {enabled_tools} tools ({pinned} pinned direct, rest {via})")
                    } else if cached.is_some() {
                        format!("proxy, {enabled_tools} tools {via}")
                    } else {
                        format!("proxy {via}")
                    }
                }
            };
            let desc_suffix = if srv.description.trim().is_empty() {
                String::new()
            } else {
                format!(
                    " - {}",
                    crate::util::text::truncate_utf8(srv.description.trim(), 48)
                )
            };
            entries.push(format!("`{}` ({mode_desc}{desc_suffix})", srv.alias));
        }
        if enabled_servers.len() > 12 {
            entries.push(format!("+{} more", enabled_servers.len() - 12));
        }

        let mut summary = format!(
            " Aggregated external MCP servers mounted behind this endpoint: {}.",
            entries.join("; ")
        );
        if has_direct_tools {
            summary.push_str(" Direct/pinned upstream tools use `{alias}__{tool}` names and do not accept a Coding Tools `workspace_id`.");
        }
        if has_proxy_servers {
            summary.push_str(" For proxy-mode upstream servers, call the server's `<alias>__mcp(action=search|call)` facade (or mcp_upstream_list / mcp_upstream_tools / mcp_upstream_call) to inspect schemas and invoke tools.");
        }
        Some(crate::util::text::truncate_utf8(&summary, 1024).to_string())
    }

    pub fn overview(&self, settings_override: Option<&AppSettings>) -> UpstreamMcpOverviewDto {
        let settings = effective_settings(settings_override);
        let cfg = &settings.upstream_mcp;
        self.ensure_catalog_loaded();
        let catalogs = self.catalogs.read().unwrap_or_else(|e| e.into_inner());

        let builtin_tool_count = crate::tools::list_tools_for_profile("compact").len()
            + crate::mcp::gateway::gateway_tool_definitions().len()
            + crate::computer::tool_definitions().len();

        let (direct_exposed_tool_count, proxy_facade_tool_count, has_proxy, facade_by_server) =
            if cfg.enabled {
                let index = self.cached_direct_index(cfg);
                (
                    index.tools.len(),
                    index.facade_tools.len(),
                    index.has_proxy,
                    Arc::clone(&index.facade_by_server_id),
                )
            } else {
                (0, 0, false, Arc::new(HashMap::new()))
            };
        let proxy_meta_tool_count = if cfg.enabled && (has_proxy || cfg.always_expose_proxy_tools) {
            proxy_meta_tool_definitions().len()
        } else {
            0
        };

        let mut occupied = reserved_builtin_tool_names();
        for facade_name in facade_by_server.values() {
            occupied.insert(facade_name.clone());
        }
        let servers = cfg
            .servers
            .iter()
            .map(|srv| {
                let facade_name = facade_by_server.get(&srv.id).cloned();
                self.build_server_overview(
                    srv,
                    cfg.enabled,
                    catalogs.get(&srv.id),
                    facade_name,
                    &mut occupied,
                )
            })
            .collect();

        UpstreamMcpOverviewDto {
            enabled: cfg.enabled,
            always_expose_proxy_tools: cfg.always_expose_proxy_tools,
            expose_per_server_proxy_tools: cfg.expose_per_server_proxy_tools,
            builtin_tool_count,
            direct_exposed_tool_count,
            proxy_meta_tool_count,
            proxy_facade_tool_count,
            total_exposed_tool_count: builtin_tool_count
                + direct_exposed_tool_count
                + proxy_meta_tool_count
                + proxy_facade_tool_count,
            direct_tools_warning_threshold: clamp_direct_tools_warning_threshold(
                cfg.direct_tools_warning_threshold,
            ),
            servers,
        }
    }

    fn build_server_overview(
        &self,
        srv: &UpstreamServerConfig,
        hub_enabled: bool,
        cached: Option<&CachedUpstreamCatalog>,
        facade_tool_name: Option<String>,
        occupied: &mut HashSet<String>,
    ) -> UpstreamServerOverviewDto {
        let slot = self.slot_for(&srv.id);
        let runtime = slot.snapshot_status(hub_enabled && srv.enabled, cached);
        let mut tools = Vec::new();
        let mut enabled_count = 0usize;
        let mut pinned_direct_count = 0usize;
        if let Some(cat) = cached {
            for tool in &cat.tools {
                let disabled = srv.is_tool_disabled(&tool.name);
                let pinned_direct = !disabled
                    && srv.expose_mode == UpstreamExposeMode::Proxy
                    && srv.is_tool_pinned_direct(&tool.name);
                if !disabled {
                    enabled_count += 1;
                }
                if pinned_direct {
                    pinned_direct_count += 1;
                }
                let exposed_name = compute_exposed_tool_name(&srv.alias, &tool.name, occupied);
                let occupies_direct = srv.enabled
                    && !disabled
                    && (srv.expose_mode == UpstreamExposeMode::Direct || pinned_direct);
                if occupies_direct {
                    occupied.insert(exposed_name.clone());
                }
                tools.push(UpstreamToolItemDto {
                    original_name: tool.name.clone(),
                    exposed_name,
                    title: tool.title.clone(),
                    description: tool.description.clone(),
                    disabled,
                    pinned_direct,
                    input_schema: tool.input_schema.clone(),
                });
            }
        }
        UpstreamServerOverviewDto {
            config: srv.clone(),
            runtime,
            total_tool_count: tools.len(),
            enabled_tool_count: enabled_count,
            pinned_direct_tool_count: pinned_direct_count,
            facade_tool_name,
            tools,
        }
    }
}

/// Validate and normalize an `UpstreamServerConfig` prior to persistence.
pub fn validate_and_normalize_server(
    server: &mut UpstreamServerConfig,
    existing_servers: &[UpstreamServerConfig],
    self_loop: &SelfLoopContext,
) -> Result<(), String> {
    if server.id.trim().is_empty() {
        server.id = format!("up-{}", &uuid::Uuid::new_v4().to_string()[..12]);
    }
    server.alias = normalize_alias(&server.alias)?;
    let dup_alias = existing_servers
        .iter()
        .any(|other| other.id != server.id && other.alias.eq_ignore_ascii_case(&server.alias));
    if dup_alias {
        return Err(format!("别名 `{}` 已被其他上游 MCP 服务占用", server.alias));
    }
    server.name = server.name.trim().to_string();
    if server.name.is_empty() {
        server.name = server.alias.clone();
    }
    server.description = server.description.trim().to_string();
    server.clamp_timeouts();

    match &mut server.transport {
        UpstreamTransportConfig::Stdio {
            command, args, cwd, ..
        } => {
            *command = command.trim().to_string();
            if command.is_empty() {
                return Err("Stdio MCP 启动命令不能为空".into());
            }
            *args = args
                .iter()
                .map(|a| a.to_string())
                .filter(|a| !a.is_empty())
                .collect();
            if let Some(dir) = cwd.as_mut() {
                let trimmed = dir.trim().to_string();
                if trimmed.is_empty() {
                    *cwd = None;
                } else {
                    *dir = trimmed;
                }
            }
        }
        UpstreamTransportConfig::StreamableHttp { url, .. }
        | UpstreamTransportConfig::Sse { url, .. } => {
            *url = validate_http_url(url)?;
        }
    }

    if let Some(reason) = detect_self_loop(&server.transport, self_loop) {
        return Err(reason);
    }

    Ok(())
}

pub(super) enum SettingsRef<'a> {
    Borrowed(&'a AppSettings),
    Owned(Arc<AppSettings>),
}

impl std::ops::Deref for SettingsRef<'_> {
    type Target = AppSettings;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Borrowed(settings) => settings,
            Self::Owned(settings) => settings.as_ref(),
        }
    }
}

pub(super) fn effective_settings(override_snap: Option<&AppSettings>) -> SettingsRef<'_> {
    match override_snap {
        Some(settings) => SettingsRef::Borrowed(settings),
        None => SettingsRef::Owned(AppSettings::load_shared_or_default()),
    }
}
