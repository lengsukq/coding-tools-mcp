//! Upstream MCP Hub: aggregates external Stdio, Streamable HTTP, and Legacy SSE
//! MCP servers behind Coding Tools MCP's single Global MCP endpoint.

mod client;
pub mod import;
mod manager;
mod model;
pub mod naming;
pub mod proxy_tools;
mod rpc_mux;
pub mod takeover;
mod transport_http;
mod transport_sse;
mod transport_stdio;

pub use import::{
    parse_mcp_servers_json, scan_local_mcp_clients, ImportSelectionItem, ImportedUpstreamCandidate,
};
pub use manager::{
    terminate_all_managed_children_sync, validate_and_normalize_server, DirectToolRoute,
    FacadeToolRoute, UpstreamCallOutcome, UpstreamHub,
};
pub use model::{
    clamp_direct_tools_warning_threshold, detect_self_loop, env_secret_item_id,
    header_secret_item_id, is_sensitive_key, validate_http_url, CachedUpstreamCatalog,
    CachedUpstreamTool, SelfLoopContext, UpstreamExposeMode, UpstreamMcpConfig,
    UpstreamMcpOverviewDto, UpstreamSecretPatch, UpstreamServerConfig, UpstreamServerOverviewDto,
    UpstreamServerRuntimeDto, UpstreamTestSyncResultDto, UpstreamToolItemDto,
    UpstreamTransportConfig, DEFAULT_CALL_TIMEOUT_SECS, DEFAULT_IDLE_TIMEOUT_SECS,
    DIRECT_TOOLS_WARNING_THRESHOLD, MAX_DIRECT_TOOLS_WARNING_THRESHOLD,
    MIN_DIRECT_TOOLS_WARNING_THRESHOLD, UPSTREAM_BEARER_SECRETS_SCOPE, UPSTREAM_ENV_SECRETS_SCOPE,
    UPSTREAM_HEADER_SECRETS_SCOPE, UPSTREAM_ORIGIN_HEADER,
};
pub use proxy_tools::{
    build_server_proxy_facade_tool_definition, is_proxy_facade_tool_name, is_proxy_meta_tool,
    proxy_meta_tool_definitions, proxy_meta_tool_definitions_for, ProxyServerSummary,
    TOOL_UPSTREAM_CALL, TOOL_UPSTREAM_LIST, TOOL_UPSTREAM_TOOLS,
};
pub use takeover::{
    apply_harness_takeovers, default_backup_dir, ensure_local_stdio_bridge_ready,
    list_takeover_backups_at, preview_harness_takeover, restore_takeover_backup_at,
    HarnessTakeoverAppliedDto, HarnessTakeoverBackupRecord, HarnessTakeoverPlanItem,
    ResolvedConnectMode, TakeoverConnectMode,
};

#[cfg(test)]
mod tests;
