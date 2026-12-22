//! What the agent needs on this machine: a Chromium browser and the werkright account.

use schemars::JsonSchema;
use serde::Serialize;
use std::path::PathBuf;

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
        checks: vec![chrome(), account()],
    }
}

fn account() -> Check {
    let ok = crate::account::signed_in();
    Check { name: "account".into(), ok, detail: if ok { "signed in".into() } else { "not signed in, run `werkright login`".into() } }
}

fn chrome() -> Check {
    let found = browser();
    Check {
        name: "browser".into(),
        ok: found.is_some(),
        detail: found.map_or("no Chrome, Edge, Brave or Chromium found, the agent runs one with a profile of its own".into(), |p| p.display().to_string()),
    }
}

/// The installed browser the agent runs, Chrome first.
pub fn browser() -> Option<PathBuf> {
    candidates().into_iter().find(|p| p.exists())
}

fn candidates() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        ["Google Chrome", "Microsoft Edge", "Brave Browser", "Chromium"].iter().map(|app| format!("/Applications/{app}.app/Contents/MacOS/{app}").into()).collect()
    } else if cfg!(target_os = "windows") {
        let bases: Vec<PathBuf> = ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect();
        ["Google/Chrome/Application/chrome.exe", "Microsoft/Edge/Application/msedge.exe", "BraveSoftware/Brave-Browser/Application/brave.exe"]
            .iter()
            .flat_map(|exe| bases.iter().map(move |base| base.join(exe)))
            .collect()
    } else {
        let dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|paths| std::env::split_paths(&paths).collect()).unwrap_or_default();
        ["google-chrome", "google-chrome-stable", "microsoft-edge", "microsoft-edge-stable", "brave", "brave-browser", "chromium", "chromium-browser"]
            .iter()
            .flat_map(|bin| dirs.iter().map(move |dir| dir.join(bin)))
            .collect()
    }
}
