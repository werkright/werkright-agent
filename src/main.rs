mod account;
mod browser;
mod loopback;
mod mcp;
mod texts;
mod tools;
mod update;

use anyhow::Result;
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use tools::{daily, report, status};

#[derive(Parser)]
#[command(name = "werkright", version, about = "Runs werkright site flows in your own browser, nothing is sent without your approval")]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Serve the agent's tools over MCP on stdio, for AI assistants that start it as a subprocess.
    Mcp,
    /// Show the versions and check this machine for what the agent needs, exits non zero when something is missing.
    Status,
    /// Show the last daily run, exits non zero when none finished in the last day.
    Daily,
    /// Whether failed forms are reported to werkright without asking each time, without the page, the message and your answers.
    Reports { choice: Choice },
    /// Connect this agent to your werkright account: approve it in the browser once.
    Login,
    /// Forget this machine's werkright token. Disconnect it in the account settings to revoke it.
    Logout,
}

#[derive(Clone, Copy, ValueEnum)]
enum Choice {
    On,
    Off,
}

fn main() -> Result<()> {
    // Without a command it shows what it can do, that is no error.
    let Some(cmd) = Cli::parse().cmd else { return Ok(Cli::command().print_help()?) };
    #[cfg(target_os = "linux")]
    desktop();
    let runtime = tokio::runtime::Runtime::new()?;
    let done = runtime.block_on(run(cmd));
    if let Err(e) = &done {
        eprintln!("Error: {e:#}");
    }
    // Dropping the runtime would wait for the thread that reads stdin.
    std::process::exit(done.is_err().into())
}

/// Some assistants start us without the desktop's settings, then no browser opens. The user's session knows them.
#[cfg(target_os = "linux")]
fn desktop() {
    const NEEDED: [&str; 4] = ["DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS"];
    if NEEDED[..2].iter().any(|name| std::env::var_os(name).is_some()) {
        return;
    }
    let mut ask = std::process::Command::new("systemctl");
    ask.args(["--user", "show-environment"]);
    if std::env::var_os("XDG_RUNTIME_DIR").is_none()
        && let Some(home) = dirs::home_dir()
        && let Ok(owner) = std::fs::metadata(home)
    {
        ask.env("XDG_RUNTIME_DIR", format!("/run/user/{}", std::os::unix::fs::MetadataExt::uid(&owner)));
    }
    let Ok(session) = ask.output() else { return };
    for (name, value) in String::from_utf8_lossy(&session.stdout).lines().filter_map(|l| l.split_once('=')) {
        if NEEDED.contains(&name) && std::env::var_os(name).is_none() {
            // SAFETY: no other thread runs yet.
            unsafe { std::env::set_var(name, value) };
        }
    }
}

async fn run(cmd: Cmd) -> Result<()> {
    match cmd {
        Cmd::Mcp => mcp::serve().await,
        Cmd::Daily => {
            if !daily::check()? {
                std::process::exit(1);
            }
            Ok(())
        }
        Cmd::Reports { choice } => report::choose(matches!(choice, Choice::On)),
        Cmd::Login => account::login(true).await,
        Cmd::Logout => account::logout(),
        Cmd::Status => {
            let report = status::diagnose().await;
            println!("werkright agent {}, site format {}", report.agent, report.spec_format);
            for check in &report.checks {
                println!("{} {}: {}", if check.ok { "ok  " } else { "miss" }, check.name, check.detail);
            }
            if let Some(update) = &report.update {
                eprintln!("{update}");
            }
            if report.checks.iter().any(|c| !c.ok) {
                std::process::exit(1);
            }
            Ok(())
        }
    }
}
