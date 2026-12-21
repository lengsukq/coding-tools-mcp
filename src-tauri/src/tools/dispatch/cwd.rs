use std::path::Path;

use serde_json::{json, Value};

use crate::tools::context::ToolContext;
use crate::tools::workspace::{tool_ok, WorkspaceError};

pub(super) fn apply_default_cwd(ctx: &ToolContext, name: &str, args: &Value) -> Value {
    let base = if ctx.default_cwd_path() == ctx.workspace.root() {
        ".".to_string()
    } else {
        ctx.default_cwd_display()
    };
    if base == "." {
        return args.clone();
    }

    let mut effective = args.clone();
    match name {
        "exec_command" if effective.get("workdir").is_none() && effective.get("cwd").is_none() => {
            effective["workdir"] = Value::String(base);
        }
        "list_dir" | "list_files" | "git_status" | "git_log" => {
            let path = effective.get("path").and_then(Value::as_str).unwrap_or(".");
            effective["path"] = Value::String(prefix_relative_path(&base, path));
        }
        "read_file" | "search_text" | "grep_text" | "grep" | "git_blame" | "view_image" => {
            if let Some(path) = effective.get("path").and_then(Value::as_str) {
                effective["path"] = Value::String(prefix_relative_path(&base, path));
            }
        }
        "git_diff" => {
            if let Some(path) = effective.get("path").and_then(Value::as_str) {
                effective["path"] = Value::String(prefix_relative_path(&base, path));
            }
            if let Some(paths) = effective.get("paths").and_then(Value::as_array).cloned() {
                effective["paths"] = Value::Array(
                    paths
                        .iter()
                        .map(|path| {
                            path.as_str()
                                .map(|value| Value::String(prefix_relative_path(&base, value)))
                                .unwrap_or_else(|| path.clone())
                        })
                        .collect(),
                );
            }
        }
        "apply_patch" | "patch_check" => {
            if let Some(patch) = effective.get("patch").and_then(Value::as_str) {
                effective["patch"] = Value::String(prefix_patch_paths(&base, patch));
            }
        }
        _ => {}
    }
    effective
}

fn prefix_relative_path(base: &str, path: &str) -> String {
    if path == "." || path.is_empty() {
        return base.to_string();
    }
    if Path::new(path).is_absolute() || path.starts_with("..") {
        return path.to_string();
    }
    format!("{base}/{}", path.trim_start_matches("./"))
}

fn prefix_patch_paths(base: &str, patch: &str) -> String {
    patch
        .lines()
        .map(|line| {
            for marker in [
                "--- a/",
                "+++ b/",
                "*** Add File: ",
                "*** Update File: ",
                "*** Delete File: ",
            ] {
                if let Some(path) = line.strip_prefix(marker) {
                    let prefixed = prefix_relative_path(base, path.trim());
                    return format!("{marker}{prefixed}");
                }
            }
            line.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn server_info(ctx: &ToolContext, args: &Value) -> Result<Value, WorkspaceError> {
    let tools = crate::tools::registry::exposed_tool_names_cached(ctx.tool_profile);
    let history_context = crate::tools::history::context_snapshot(ctx).ok().flatten();
    let known_schema_hash = args.get("known_schema_hash").and_then(Value::as_str);
    let runtime =
        crate::tools::runtime_info::fingerprint(ctx.tool_profile.as_str(), known_schema_hash);
    Ok(tool_ok(json!({
        "server": "coding-tools-mcp",
        "title": "Coding Tools MCP",
        "version": env!("CARGO_PKG_VERSION"),
        "runtime": runtime,
        "protocol_version": crate::mcp::LATEST_PROTOCOL_VERSION,
        "supported_protocol_versions": crate::mcp::SUPPORTED_PROTOCOL_VERSIONS,
        "workspace": ctx.workspace.root_display(),
        "additional_read_directories": ctx.workspace.additional_read_roots().iter().map(|path| path.to_string_lossy()).collect::<Vec<_>>(),
        "permission_mode": ctx.policy.permission_mode.as_str(),
        "permission_source": ctx.policy.permission_source,
        "command_allowlist_enforced": !ctx.policy.skip_permission_gates(),
        "high_risk_temporary_authorization": crate::tools::risk_grant::status(),
        "default_cwd": ctx.default_cwd_display(),
        "network_allowed": ctx.policy.network_allowed(),
        "tool_profile": ctx.tool_profile.as_str(),
        "history_recording": ctx.history_recording,
        "history_context_sessions": ctx.history_context_sessions,
        "history_context_revision": history_context
            .as_ref()
            .and_then(|value| value.get("context_revision")),
        "context_audit": ctx.context_audit_snapshot(),
        "auth_enabled": ctx.auth.auth_enabled(),
        "auth_type": ctx.auth.auth_type,
        "endpoint_path": "/mcp",
        "change_review": {
            "supported": true,
            "scope": "eligible source mutations",
            "review_path": "/review/{change_id}",
            "behavior": "Use the exact review_url returned by a write tool; never expose review_token separately."
        },
        "tool_api": crate::tools::registry::tool_api_descriptor(),
        "tools": tools,
        "tool_count": tools.len()
    })))
}

pub fn check_exec_environment(ctx: &ToolContext) -> Result<Value, WorkspaceError> {
    Ok(tool_ok(json!({
        "workspace": ctx.workspace.root_display(),
        "permission_mode": ctx.policy.permission_mode.as_str(),
        "permission_source": ctx.policy.permission_source,
        "command_allowlist_enforced": !ctx.policy.skip_permission_gates(),
        "network_allowed": ctx.policy.network_allowed(),
        "high_risk_temporary_authorization": crate::tools::risk_grant::status(),
        "landlock_enabled": false,
        "filesystem_sandbox": {
            "available": false,
            "enforced": false,
            "default_scope": "workspace",
            "host_scope_available": false
        },
        "global_tmp_write": if ctx.policy.skip_permission_gates() { "allowed" } else { "tmp-prefix" },
        "workspace_exec_available": true,
        "workspace_exec_sandbox_enforced": false,
        "workspace_exec_boundary": "policy_only",
        "system_command_allowlist": ctx.policy.allowed_commands.iter().cloned().collect::<Vec<_>>(),
        "configured_executable_paths": ctx.executable_paths.iter().map(|path| path.display().to_string()).collect::<Vec<_>>(),
        "workspace_local_entries": {
            "enabled": ctx.policy.workspace_local_entries,
            "script_extensions": ctx.policy.workspace_script_extensions.iter().cloned().collect::<Vec<_>>(),
            "resolution": "workdir_first"
        },
        // Backward-compatible alias for older MCP clients.
        "allowed_commands": ctx.policy.allowed_commands.iter().cloned().collect::<Vec<_>>(),
        "warnings": ["Workspace 子进程当前允许执行，但尚未启用操作系统级文件系统沙箱"]
    })))
}

pub fn get_default_cwd(ctx: &ToolContext) -> Result<Value, WorkspaceError> {
    Ok(tool_ok(json!({
        "workspace": ctx.workspace.root_display(),
        "default_cwd": ctx.default_cwd_display(),
        "resolved_cwd": ctx.default_cwd_path().display().to_string()
    })))
}

pub fn set_default_cwd(ctx: &ToolContext, args: &Value) -> Result<Value, WorkspaceError> {
    let path = args.get("path").and_then(Value::as_str).unwrap_or(".");
    let resolved = ctx.workspace.resolve_existing(path)?;
    if !resolved.path.is_dir() {
        return Err(WorkspaceError::not_a_directory(
            "Default cwd must be a directory",
        ));
    }
    ctx.set_default_cwd(resolved.path.clone());
    Ok(tool_ok(json!({
        "workspace": ctx.workspace.root_display(),
        "default_cwd": resolved.display,
        "resolved_cwd": resolved.path.display().to_string()
    })))
}
