//! The agent's MCP server on stdio. Stdout carries the protocol, so nothing else may print there.

use crate::doctor;
use anyhow::Result;
use rmcp::handler::server::wrapper::Json;
use rmcp::model::{Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ServerHandler, ServiceExt, tool, tool_handler, tool_router};

#[derive(Clone)]
pub struct Agent;

#[tool_router]
impl Agent {
    #[tool(name = "status", description = "Agent and engine versions, and whether Chrome and the browser extension bridge are set up on this machine")]
    fn status(&self) -> Json<doctor::Report> {
        Json(doctor::diagnose())
    }
}

#[tool_handler]
impl ServerHandler for Agent {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("werkright", env!("CARGO_PKG_VERSION")))
            .with_instructions("werkright runs site flows in the user's own browser. Nothing is ever sent to a site without the user approving the exact text first.")
    }
}

pub async fn serve() -> Result<()> {
    eprintln!("werkright agent {} serving MCP on stdio", env!("CARGO_PKG_VERSION"));
    Agent.serve(rmcp::transport::stdio()).await?.waiting().await?;
    Ok(())
}
