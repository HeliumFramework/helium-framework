pub mod client;
pub mod client_http;
pub mod http;
pub mod server;

#[cfg(test)]
mod tests;

use helium_core::{HumanDecisionKind, RunState};
use std::path::Path;

pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

pub use client::{invoke_mcp_tool, render_json_templates, McpError, McpToolRequest, McpToolResult};
pub use server::{
    handle_jsonrpc_message, run_mcp_http_server, run_mcp_stdio_server, McpHttpServerConfig,
    MCP_SERVER_INSTRUCTIONS,
};

/// Hook injected by the host runtime (e.g. `helium-exec::Engine`) so `helium-mcp`
/// can record human gate decisions without introducing a circular crate dependency.
pub trait DecisionHandler: Send + Sync {
    fn record_human_decision(
        &self,
        workdir: &Path,
        run_id: &str,
        decision: HumanDecisionKind,
        comment: Option<String>,
    ) -> Result<RunState, String>;
}
