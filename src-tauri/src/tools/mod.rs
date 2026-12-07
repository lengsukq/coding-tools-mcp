pub mod context;
pub mod dispatch;
pub mod error;
pub mod exec;
pub mod file;
pub mod git;
pub mod history;
mod image_tool;
pub mod manage;
pub mod patch;
pub mod planning;
pub mod policy;
pub mod registry;
mod review_tool;
pub(crate) mod risk_grant;
mod runtime_info;
pub mod session;
pub mod skill;
mod tool_output;
pub mod workspace;

pub use context::{SharedToolContext, ToolContext};
/// 唯一工具执行入口；MCP 必须调用此函数，不得分叉实现。
pub use dispatch::call_tool;
pub use policy::PolicySettings;
pub use registry::{exposed_tool_names, is_allowed_tool, list_tools_for_profile};
pub use workspace::{wrap_mcp_tool_result, Workspace};
