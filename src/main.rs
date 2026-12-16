mod doctor;
mod mcp;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "werkright", version, about = "Runs werkright site flows in your own browser, nothing is sent without your approval")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Serve the agent's tools over MCP on stdio, for AI assistants that start it as a subprocess.
    Mcp,
    /// Show the agent and engine versions and what this machine is missing.
    Status,
    /// Check this machine for what the agent needs, exits non zero when something is missing.
    Doctor,
}

#[tokio::main]
async fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::Mcp => mcp::serve().await,
        Cmd::Status => {
            println!("{}", serde_json::to_string_pretty(&doctor::diagnose())?);
            Ok(())
        }
        Cmd::Doctor => {
            let report = doctor::diagnose();
            for check in &report.checks {
                println!("{} {}: {}", if check.ok { "ok  " } else { "miss" }, check.name, check.detail);
            }
            if report.checks.iter().any(|c| !c.ok) {
                std::process::exit(1);
            }
            Ok(())
        }
    }
}
