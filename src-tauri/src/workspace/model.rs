use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceProfile {
    pub id: String,
    pub name: String,
    pub path: String,
    /// Whether this workspace is exposed to MCP clients and available for selection.
    /// The desktop UI still lists disabled workspaces so owners can re-enable them.
    #[serde(default = "default_workspace_enabled")]
    pub enabled: bool,
    /// 0.2 legacy transport config. Read only for 0.3 migration and never persisted again.
    #[serde(default, skip_serializing)]
    pub tunnel: TunnelConfig,
    /// 0.2 legacy per-workspace auth. Read only for 0.3 migration and never persisted again.
    #[serde(default, skip_serializing)]
    pub auth: AuthConfig,
    pub runtime: RuntimeConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TunnelType(String);

impl TunnelType {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<String> for TunnelType {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for TunnelType {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AuthType(String);

impl AuthType {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_oauth(&self) -> bool {
        self.as_str() == "oauth"
    }

    pub fn is_bearer(&self) -> bool {
        self.as_str() == "bearer"
    }

    pub fn is_enabled(&self) -> bool {
        self.as_str() != "noauth"
    }
}

impl From<String> for AuthType {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for AuthType {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunnelConfig {
    #[serde(rename = "type", default = "default_tunnel_type")]
    pub tunnel_type: TunnelType,
    #[serde(default)]
    pub public_url: String,
    #[serde(default)]
    pub frp_server: String,
    #[serde(default)]
    pub frp_subdomain: String,
    #[serde(default)]
    pub frp_profile_id: String,
    #[serde(default = "default_frp_server_port")]
    pub frp_server_port: u16,
    #[serde(default = "default_cloudflare_mode")]
    pub cloudflare_mode: String,
    /// When true, apply global proxy from Settings → General when starting the tunnel.
    #[serde(default = "default_use_proxy")]
    pub use_proxy: bool,
    /// Route this service through the shared global gateway instead of a dedicated tunnel.
    #[serde(default)]
    pub use_global_gateway: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthConfig {
    #[serde(rename = "type", default = "default_auth_type")]
    pub auth_type: AuthType,
    #[serde(default)]
    pub oauth_client_id: String,
    #[serde(default)]
    pub use_shared_secrets: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeConfig {
    #[serde(default = "default_tool_profile")]
    pub tool_profile: String,
    /// Persist the current MCP conversation through explicit checkpoint calls.
    #[serde(default = "default_history_recording")]
    pub history_recording: bool,
    /// Numeric history archives selected by the desktop UI for context injection.
    #[serde(default)]
    pub history_context_sessions: Vec<u64>,
    #[serde(default = "default_permission_mode")]
    pub permission_mode: String,
    /// New workspaces inherit the app-level permission mode and command allowlist.
    /// Legacy workspaces deserialize this as false to preserve their current behavior.
    #[serde(default)]
    pub inherit_global_execution_policy: bool,
    /// Workspace execution policy shared by MCP clients.
    #[serde(default = "default_allowed_commands")]
    pub allowed_commands: String,
    /// Additional executable search paths for workspace runtime commands.
    #[serde(default)]
    pub executable_paths: String,
    /// Explicit, workspace-specific directory grants for read-only file tools.
    #[serde(default)]
    pub additional_read_directories: String,
    /// Workspace-level instructions injected into agent context.
    #[serde(default)]
    pub ai_instructions: String,
    /// IDE / coding-agent instruction providers enabled for this workspace.
    #[serde(default)]
    pub instruction_sources: Vec<String>,
    /// IDE / coding-agent skill providers enabled for this workspace.
    #[serde(default)]
    pub skill_sources: Vec<String>,
    #[serde(default)]
    pub custom_instruction_paths: String,
    #[serde(default)]
    pub custom_skill_paths: String,
    /// Instruction document IDs explicitly excluded from injection for this workspace.
    #[serde(default)]
    pub disabled_instruction_ids: Vec<String>,
    /// Skill descriptor IDs explicitly excluded from injection for this workspace.
    #[serde(default)]
    pub disabled_skill_ids: Vec<String>,
    #[serde(default = "default_workspace_local_entries")]
    pub workspace_local_entries: bool,
    #[serde(default = "default_workspace_script_extensions")]
    pub workspace_script_extensions: String,
    /// Allow patch-based edits to high-risk repository files for this workspace.
    /// `.git/**` remains permanently protected and destructive operations keep
    /// their existing confirmation / policy gates.
    #[serde(default)]
    pub allow_high_risk_writes: bool,
    #[serde(default)]
    pub allow_global_edit: bool,
    /// Launch command requests through the user's login + interactive shell.
    #[serde(default)]
    pub native_terminal: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatusDto {
    pub state: String,
    pub pid: Option<u32>,
    pub local_message: String,
    pub public_message: String,
    pub local_endpoint: String,
    pub public_endpoint: String,
}

fn default_tunnel_type() -> TunnelType {
    "frp".into()
}

fn default_cloudflare_mode() -> String {
    "quick".to_string()
}

fn default_use_proxy() -> bool {
    true
}

fn default_auth_type() -> AuthType {
    "oauth".into()
}

fn default_frp_server_port() -> u16 {
    7000
}

fn default_tool_profile() -> String {
    "compact".to_string()
}

fn default_history_recording() -> bool {
    true
}

fn default_permission_mode() -> String {
    "trusted".to_string()
}

fn default_allowed_commands() -> String {
    "pytest,python,python3,npm,npx,node,pnpm,yarn,make,mvn,mvnw,gradle,gradlew,cargo,go,ruff,mypy,eslint,tsc,git,cmd,powershell,pwsh".to_string()
}

fn default_workspace_local_entries() -> bool {
    true
}

fn default_workspace_script_extensions() -> String {
    ".exe,.bat,.cmd,.ps1".to_string()
}

fn default_workspace_enabled() -> bool {
    true
}

pub const DEFAULT_WORKSPACE_ID: &str = "default";

impl RuntimeConfig {
    pub(crate) fn uses_legacy_default_execution_policy(&self) -> bool {
        self.permission_mode == default_permission_mode()
            && self.allowed_commands == default_allowed_commands()
    }
}

impl Default for TunnelConfig {
    fn default() -> Self {
        Self {
            tunnel_type: default_tunnel_type(),
            public_url: String::new(),
            frp_server: String::new(),
            frp_subdomain: String::new(),
            frp_profile_id: String::new(),
            frp_server_port: default_frp_server_port(),
            cloudflare_mode: default_cloudflare_mode(),
            use_proxy: default_use_proxy(),
            use_global_gateway: false,
        }
    }
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            auth_type: default_auth_type(),
            oauth_client_id: String::new(),
            use_shared_secrets: false,
        }
    }
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            tool_profile: default_tool_profile(),
            history_recording: default_history_recording(),
            history_context_sessions: Vec::new(),
            permission_mode: default_permission_mode(),
            inherit_global_execution_policy: true,
            allowed_commands: default_allowed_commands(),
            executable_paths: String::new(),
            additional_read_directories: String::new(),
            ai_instructions: String::new(),
            instruction_sources: Vec::new(),
            skill_sources: Vec::new(),
            custom_instruction_paths: String::new(),
            custom_skill_paths: String::new(),
            disabled_instruction_ids: Vec::new(),
            disabled_skill_ids: Vec::new(),
            workspace_local_entries: default_workspace_local_entries(),
            workspace_script_extensions: default_workspace_script_extensions(),
            allow_high_risk_writes: false,
            allow_global_edit: false,
            native_terminal: false,
        }
    }
}

impl WorkspaceProfile {
    pub fn new(path: String, name: Option<String>) -> Self {
        let cleaned = path.trim_end_matches(['\\', '/']).to_string();
        let label = name.unwrap_or_else(|| {
            cleaned
                .replace('\\', "/")
                .split('/')
                .next_back()
                .unwrap_or("工作区")
                .to_string()
        });
        Self {
            id: uuid::Uuid::new_v4().to_string().replace('-', ""),
            name: label,
            path: cleaned,
            enabled: true,
            tunnel: TunnelConfig::default(),
            auth: AuthConfig::default(),
            runtime: RuntimeConfig::default(),
        }
    }

    /// A pre-created, opt-in workspace rooted at the current user's home directory.
    /// It is intentionally disabled and never selected automatically.
    pub fn default_workspace() -> Option<Self> {
        let home = dirs::home_dir()?;
        let mut profile = Self::new(
            home.to_string_lossy().into_owned(),
            Some("默认工作区".into()),
        );
        profile.id = DEFAULT_WORKSPACE_ID.into();
        profile.enabled = false;
        profile.runtime.tool_profile = "advanced".into();
        profile.runtime.inherit_global_execution_policy = false;
        profile.runtime.permission_mode = "dangerous".into();
        profile.runtime.allowed_commands.clear();
        profile.runtime.allow_high_risk_writes = false;
        Some(profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_workspace_defaults_to_compact_agent_workflow() {
        let profile = WorkspaceProfile::new("/tmp/compact-default".into(), None);
        assert_eq!(profile.runtime.tool_profile, "compact");
        assert_eq!(profile.runtime.permission_mode, "trusted");
        assert!(profile.runtime.inherit_global_execution_policy);
        assert!(profile.runtime.workspace_local_entries);
        assert!(profile.runtime.history_recording);
        assert!(!profile.runtime.allow_high_risk_writes);
    }
}
