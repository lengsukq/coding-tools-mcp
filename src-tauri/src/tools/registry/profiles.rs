use std::sync::OnceLock;

use serde_json::{json, Value};

use super::{input_schema, tool_definition, P0_TOOLS};

pub(crate) const TOOL_PROFILE_COUNT: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolProfile {
    Compact,
    Core,
    Advanced,
    ReadOnly,
    CompatReadonlyAll,
}

impl ToolProfile {
    pub fn from_config(value: &str) -> Self {
        match value {
            "compact" => Self::Compact,
            "advanced" => Self::Advanced,
            "read-only" => Self::ReadOnly,
            "compat-readonly-all" => Self::CompatReadonlyAll,
            _ => Self::Core,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Core => "core",
            Self::Advanced => "advanced",
            Self::ReadOnly => "read-only",
            Self::CompatReadonlyAll => "compat-readonly-all",
        }
    }

    pub(crate) const fn index(self) -> usize {
        match self {
            Self::Compact => 0,
            Self::Core => 1,
            Self::Advanced => 2,
            Self::ReadOnly => 3,
            Self::CompatReadonlyAll => 4,
        }
    }

    pub fn is_compact(self) -> bool {
        self == Self::Compact
    }

    fn is_compat_readonly_all(self) -> bool {
        self == Self::CompatReadonlyAll
    }
}

/// Legacy-compatible core surface. It keeps lifecycle-specific tool names while
/// also exposing the Stable Tool API v2 managers so MCP clients can migrate
/// without a flag day.
pub const CORE_TOOLS: &[&str] = &[
    "server_info",
    "change_review",
    "history_manage",
    "planning_manage",
    "task_manage",
    "history_session_bootstrap",
    "history_session_checkpoint",
    "history_session_validate",
    "history_session_search",
    "history_session_read",
    "planning_state",
    "create_goal",
    "update_goal",
    "create_plan",
    "update_plan",
    "request_goal_review",
    "request_plan_review",
    "capability_health_check",
    "check_exec_environment",
    "get_default_cwd",
    "set_default_cwd",
    "list_skills",
    "get_skill",
    "read_file",
    "list_dir",
    "list_files",
    "search_text",
    "grep_text",
    "apply_patch",
    "exec_command",
    "write_stdin",
    "kill_session",
    "read_output",
    "git_status",
    "git_diff",
    "git_log",
    "git_show",
    "git_blame",
    "view_image",
];

/// Compact default surface: keep ordinary development tools plus the Stable Tool
/// API v2 managers while moving lifecycle-specific compatibility tools, skills,
/// harness internals, and permission helpers to legacy/advanced profiles.
pub const COMPACT_TOOLS: &[&str] = &[
    "server_info",
    "change_review",
    "history_manage",
    "planning_manage",
    "read_file",
    "list_dir",
    "list_files",
    "search_text",
    "grep_text",
    "apply_patch",
    "patch_check",
    "exec_command",
    "write_stdin",
    "kill_session",
    "read_output",
    "git_status",
    "git_diff",
    "git_log",
    "git_show",
    "git_blame",
    "view_image",
];

pub const CORE_READ_ONLY_TOOLS: &[&str] = &[
    "server_info",
    "change_review",
    "planning_state",
    "check_exec_environment",
    "get_default_cwd",
    "list_skills",
    "get_skill",
    "read_file",
    "list_dir",
    "list_files",
    "search_text",
    "grep_text",
    "read_output",
    "git_status",
    "git_diff",
    "git_log",
    "git_show",
    "git_blame",
    "view_image",
];

/// Legacy compatibility tools that remain callable by name but must not be advertised to
/// MCP clients. `request_permissions` cannot persist a grant for ChatGPT in trusted/safe
/// mode, so advertising it encourages retry loops after policy errors.
const CLIENT_HIDDEN_TOOLS: &[&str] = &["request_permissions"];

static EXPOSED_NAMES_CACHE: [OnceLock<Vec<&'static str>>; TOOL_PROFILE_COUNT] = [
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
];

static TOOL_LIST_CACHE: [OnceLock<Vec<Value>>; TOOL_PROFILE_COUNT] = [
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
];

pub fn is_allowed_tool(name: &str) -> bool {
    super::tool_definition(name).is_some()
}

pub fn canonical_tool_name(name: &str) -> &str {
    match name {
        "grep" => "grep_text",
        _ => name,
    }
}

pub(crate) fn exposed_tool_names_cached(profile: ToolProfile) -> &'static [&'static str] {
    EXPOSED_NAMES_CACHE[profile.index()]
        .get_or_init(|| build_exposed_tool_names(profile))
        .as_slice()
}

pub fn exposed_tool_names(tool_profile: &str) -> Vec<&'static str> {
    exposed_tool_names_cached(ToolProfile::from_config(tool_profile)).to_vec()
}

fn build_exposed_tool_names(profile: ToolProfile) -> Vec<&'static str> {
    let names = match profile {
        ToolProfile::Compact => COMPACT_TOOLS.to_vec(),
        ToolProfile::ReadOnly => CORE_READ_ONLY_TOOLS.to_vec(),
        ToolProfile::Advanced | ToolProfile::CompatReadonlyAll => {
            P0_TOOLS.iter().map(|tool| tool.name).collect()
        }
        ToolProfile::Core => CORE_TOOLS.to_vec(),
    };

    names
        .into_iter()
        .filter(|name| !CLIENT_HIDDEN_TOOLS.contains(name))
        .collect()
}

fn compact_description<'a>(name: &str, fallback: &'a str) -> &'a str {
    match name {
        "server_info" => "Return compact server and workspace metadata.",
        "change_review" => {
            "Create a frozen Workspace or Session aggregate diff and return a remote review_url."
        }
        "history_manage" => "Manage project history through one stable action-based API.",
        "planning_manage" => {
            "Manage Goal and Plan state through one stable action-based API. Goal/Plan writes remain allowed in Plan mode."
        }
        "read_file" => "Read a bounded UTF-8 text range from a workspace file.",
        "search_text" | "grep_text" => "Search workspace text with bounded previews.",
        "apply_patch" => "Apply a workspace patch and return a change summary.",
        "exec_command" => "Run an allowed workspace command with bounded output. Set tty=true to create a persistent interactive PTY session on macOS/Linux; continue it with write_stdin and inspect it with read_output.",
        "write_stdin" => "Write to a running command session with bounded output.",
        "read_output" => "Read a bounded page from a command output session.",
        "git_diff" => "Return bounded Git diff output.",
        _ => fallback,
    }
}

pub fn list_tools_for_profile(tool_profile: &str) -> Vec<Value> {
    let profile = ToolProfile::from_config(tool_profile);
    TOOL_LIST_CACHE[profile.index()]
        .get_or_init(|| build_tools_for_profile(profile))
        .clone()
}

fn build_tools_for_profile(profile: ToolProfile) -> Vec<Value> {
    let compat = profile.is_compat_readonly_all();
    exposed_tool_names_cached(profile)
        .iter()
        .filter_map(|&name| {
            tool_definition(name).map(|tool| {
                let (read_only, destructive, open_world) = if compat {
                    (true, false, false)
                } else {
                    (tool.read_only, tool.destructive, tool.open_world)
                };
                json!({
                    "name": tool.name,
                    "title": tool.title,
                    "description": if profile.is_compact() {
                        compact_description(tool.name, tool.description)
                    } else {
                        tool.description
                    },
                    "inputSchema": input_schema(tool.name),
                    "annotations": {
                        "title": tool.title,
                        "readOnlyHint": read_only,
                        "destructiveHint": destructive,
                        "idempotentHint": read_only,
                        "openWorldHint": open_world
                    }
                })
            })
        })
        .collect()
}
