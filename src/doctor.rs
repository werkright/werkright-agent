//! What the agent needs on this machine: Chrome, and the native messaging host the extension talks to.

use schemars::JsonSchema;
use serde::Serialize;
use std::path::PathBuf;

/// The name Chrome looks up when the extension connects to this binary.
pub const NATIVE_HOST: &str = "com.werkright.agent";

#[derive(Debug, Serialize, JsonSchema)]
pub struct Report {
    pub agent: String,
    /// The site spec format this agent's engine runs.
    pub spec_format: String,
    pub checks: Vec<Check>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

pub fn diagnose() -> Report {
    Report {
        agent: env!("CARGO_PKG_VERSION").into(),
        spec_format: sitedriver::FORMAT.into(),
        checks: vec![chrome(), native_host()],
    }
}

fn chrome() -> Check {
    let found = chrome_candidates().into_iter().find(|p| p.exists());
    Check {
        name: "chrome".into(),
        ok: found.is_some(),
        detail: found.map_or("Google Chrome not found, the agent drives your own Chrome through its extension".into(), |p| p.display().to_string()),
    }
}

fn chrome_candidates() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        vec!["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".into()]
    } else if cfg!(target_os = "windows") {
        ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"]
            .iter()
            .filter_map(std::env::var_os)
            .map(|base| PathBuf::from(base).join("Google/Chrome/Application/chrome.exe"))
            .collect()
    } else {
        std::env::var_os("PATH")
            .map(|paths| {
                std::env::split_paths(&paths)
                    .flat_map(|dir| ["google-chrome", "google-chrome-stable", "chrome"].map(|bin| dir.join(bin)))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Chrome reads a per user manifest naming the host binary. Windows registers it in the registry instead.
fn native_host() -> Check {
    let name = "native messaging host".to_string();
    if cfg!(target_os = "windows") {
        return Check { name, ok: false, detail: format!("registry key for {NATIVE_HOST} is not checked on Windows yet") };
    }
    let dir = if cfg!(target_os = "macos") {
        dirs::home_dir().map(|h| h.join("Library/Application Support/Google/Chrome/NativeMessagingHosts"))
    } else {
        dirs::config_dir().map(|c| c.join("google-chrome/NativeMessagingHosts"))
    };
    let Some(path) = dir.map(|d| d.join(format!("{NATIVE_HOST}.json"))) else {
        return Check { name, ok: false, detail: "no home directory".into() };
    };
    let ok = path.exists();
    Check { name, ok, detail: if ok { path.display().to_string() } else { format!("{} missing, the extension cannot reach the agent", path.display()) } }
}
