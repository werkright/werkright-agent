mod account;
mod browser;
mod mcp;
mod texts;
mod tools;

use anyhow::Result;
use clap::{Parser, Subcommand};
use tools::{daily, status};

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
    /// Show the versions and check this machine for what the agent needs, exits non zero when something is missing.
    Status,
    /// Show the last daily run, exits non zero when none finished in the last day.
    Daily,
    /// Connect this agent to your werkright account: approve it in the browser once.
    Login,
    /// Forget this machine's werkright token. Disconnect it in the account settings to revoke it.
    Logout,
}

#[tokio::main]
async fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::Mcp => mcp::serve().await,
        Cmd::Daily => {
            if !daily::check()? {
                std::process::exit(1);
            }
            Ok(())
        }
        Cmd::Login => account::login().await,
        Cmd::Logout => account::logout(),
        Cmd::Status => {
            let report = status::diagnose();
            println!("werkright agent {}, site format {}", report.agent, report.spec_format);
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
