use serde_json::{json, Value};

pub const TOOL_UPSTREAM_LIST: &str = "mcp_upstream_list";
pub const TOOL_UPSTREAM_TOOLS: &str = "mcp_upstream_tools";
pub const TOOL_UPSTREAM_CALL: &str = "mcp_upstream_call";

const MAX_MOUNTED_SUMMARY_SERVERS: usize = 12;
const MAX_MOUNTED_SUMMARY_CHARS: usize = 240;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyServerSummary {
    pub alias: String,
    pub name: String,
    pub description: String,
    pub tool_count: usize,
    pub pinned_direct_count: usize,
    pub synced: bool,
    pub facade_tool_name: Option<String>,
    pub sample_tools: Vec<String>,
}

pub fn is_proxy_meta_tool(name: &str) -> bool {
    matches!(
        name,
        TOOL_UPSTREAM_LIST | TOOL_UPSTREAM_TOOLS | TOOL_UPSTREAM_CALL
    )
}

/// Heuristic check used by audit/compaction paths to identify per-server proxy facade tools
/// (`{alias}__mcp` or collision fallback `{alias}__mcp_proxy`).
pub fn is_proxy_facade_tool_name(name: &str) -> bool {
    extract_proxy_facade_alias(name).is_some()
}

pub fn extract_proxy_facade_alias(name: &str) -> Option<&str> {
    let alias = name
        .strip_suffix("__mcp")
        .or_else(|| name.strip_suffix("__mcp_proxy"))?;
    if alias.is_empty() || alias.contains("__") {
        return None;
    }
    Some(alias)
}

pub fn proxy_meta_tool_definitions() -> Vec<Value> {
    proxy_meta_tool_definitions_for(&[])
}

pub fn proxy_meta_tool_definitions_for(summaries: &[ProxyServerSummary]) -> Vec<Value> {
    let compact_list = format_compact_proxy_list(summaries);
    let list_desc = if compact_list.is_empty() {
        "List external MCP servers aggregated in Coding Tools MCP (alias, name, description, expose_mode, runtime status, cached tool count). Call this first to discover proxy-mode upstream MCP servers.".to_string()
    } else {
        format!(
            "List aggregated proxy MCP servers ({compact_list}). Returns alias, facade tool, status, and tool counts."
        )
    };
    let tools_desc = if compact_list.is_empty() {
        "List or search tools provided by aggregated upstream MCP servers along with their exact inputSchema. Filter by server alias/id or keyword query before calling mcp_upstream_call.".to_string()
    } else {
        format!(
            "Search/list upstream MCP tools & inputSchema across ({compact_list}). Filter by server alias or keyword before calling mcp_upstream_call."
        )
    };
    let call_desc = if compact_list.is_empty() {
        "Invoke a tool exposed by an aggregated upstream MCP server. Inspect the exact server alias, tool name, and inputSchema via mcp_upstream_tools first.".to_string()
    } else {
        format!(
            "Invoke an upstream MCP tool on ({compact_list}). Inspect exact tool name & inputSchema via mcp_upstream_tools or <alias>__mcp first."
        )
    };

    vec![
        meta_tool(
            TOOL_UPSTREAM_LIST,
            "List aggregated MCP servers",
            &list_desc,
            json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
            true,
            false,
        ),
        meta_tool(
            TOOL_UPSTREAM_TOOLS,
            "Search or list upstream MCP tools",
            &tools_desc,
            json!({
                "type": "object",
                "properties": {
                    "server": {
                        "type": "string",
                        "description": "Optional upstream server alias or id from mcp_upstream_list."
                    },
                    "query": {
                        "type": "string",
                        "description": "Optional case-insensitive keyword to match tool name or description."
                    },
                    "include_schema": {
                        "type": "boolean",
                        "description": "Include full JSON inputSchema for each matched tool (default true)."
                    },
                    "offset": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Pagination offset (default 0)."
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 50,
                        "description": "Maximum tools returned per page (default 20, max 50)."
                    }
                },
                "additionalProperties": false
            }),
            true,
            false,
        ),
        meta_tool(
            TOOL_UPSTREAM_CALL,
            "Call upstream MCP tool",
            &call_desc,
            json!({
                "type": "object",
                "properties": {
                    "server": {
                        "type": "string",
                        "description": "Upstream server alias or id returned by mcp_upstream_list."
                    },
                    "tool": {
                        "type": "string",
                        "description": "Original tool name on the upstream MCP server (without alias prefix)."
                    },
                    "arguments": {
                        "type": "object",
                        "description": "JSON arguments object matching the upstream tool's inputSchema."
                    }
                },
                "required": ["server", "tool"],
                "additionalProperties": false
            }),
            false,
            true,
        ),
    ]
}

/// Build a dedicated single-server lazy proxy facade tool (`{alias}__mcp`) so even
/// name-indexed lazy MCP hosts (e.g. Antigravity, Claude Code) immediately see the
/// upstream service by name and can search/call its tools without an extra `list` round-trip.
pub fn build_server_proxy_facade_tool_definition(
    facade_name: &str,
    summary: &ProxyServerSummary,
) -> Value {
    let header = if summary.synced {
        if summary.pinned_direct_count > 0 {
            format!(
                "[MCP: {} ({}) · {} tools, {} pinned direct]",
                summary.name, summary.alias, summary.tool_count, summary.pinned_direct_count
            )
        } else {
            format!(
                "[MCP: {} ({}) · {} tools]",
                summary.name, summary.alias, summary.tool_count
            )
        }
    } else {
        format!("[MCP: {} ({})]", summary.name, summary.alias)
    };

    let mut parts = vec![header];
    let trimmed_desc = summary.description.trim();
    if !trimmed_desc.is_empty() {
        parts.push(crate::util::text::truncate_utf8(trimmed_desc, 80).to_string());
    }
    if !summary.sample_tools.is_empty() {
        let samples = summary.sample_tools.join(", ");
        parts.push(format!("e.g. {samples}."));
    }
    parts.push(
        "Use action=\"search\" to inspect exact tool names & inputSchema, then action=\"call\" to invoke."
            .to_string(),
    );
    let description = parts.join(" ");
    let title = format!("{} MCP ({})", summary.name, summary.alias);

    meta_tool(
        facade_name,
        &title,
        &description,
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["search", "call"],
                    "description": "search: list/search tools & schemas on this server; call: invoke a tool by original name."
                },
                "query": {
                    "type": "string",
                    "description": "Optional keyword filter when action=search."
                },
                "tool": {
                    "type": "string",
                    "description": "Exact original upstream tool name when action=call."
                },
                "arguments": {
                    "type": "object",
                    "description": "JSON arguments matching the upstream tool's inputSchema when action=call."
                },
                "include_schema": {
                    "type": "boolean",
                    "description": "Include full JSON inputSchema when action=search (default true)."
                },
                "offset": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "Pagination offset when action=search (default 0)."
                },
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 50,
                    "description": "Page size when action=search (default 20, max 50)."
                }
            },
            "required": ["action"],
            "additionalProperties": false
        }),
        false,
        true,
    )
}

fn format_compact_proxy_list(summaries: &[ProxyServerSummary]) -> String {
    if summaries.is_empty() {
        return String::new();
    }
    let mut parts = Vec::new();
    let mut used_chars = 0usize;
    let total = summaries.len();
    for (idx, srv) in summaries
        .iter()
        .take(MAX_MOUNTED_SUMMARY_SERVERS)
        .enumerate()
    {
        let label = if srv.synced {
            format!("{}[{}]", srv.alias, srv.tool_count)
        } else {
            srv.alias.clone()
        };
        let sep_len = if parts.is_empty() { 0 } else { 2 };
        if !parts.is_empty() && used_chars + sep_len + label.len() > MAX_MOUNTED_SUMMARY_CHARS {
            let remaining = total.saturating_sub(idx);
            parts.push(format!("+{remaining} more"));
            break;
        }
        used_chars += sep_len + label.len();
        parts.push(label);
    }
    if total > MAX_MOUNTED_SUMMARY_SERVERS && parts.len() == MAX_MOUNTED_SUMMARY_SERVERS {
        let remaining = total - MAX_MOUNTED_SUMMARY_SERVERS;
        parts.push(format!("+{remaining} more"));
    }
    parts.join(", ")
}

fn meta_tool(
    name: &str,
    title: &str,
    description: &str,
    input_schema: Value,
    read_only: bool,
    open_world: bool,
) -> Value {
    json!({
        "name": name,
        "title": title,
        "description": description,
        "inputSchema": input_schema,
        "annotations": {
            "title": title,
            "readOnlyHint": read_only,
            "destructiveHint": false,
            "idempotentHint": read_only,
            "openWorldHint": open_world
        }
    })
}
