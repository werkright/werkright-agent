//! The browser on this machine, the site flows that run in it and the page where the person approves.

pub mod flows;
pub mod page;
mod person;
pub mod record;
pub mod runs;

use std::path::PathBuf;

/// The installed browser the agent runs, Chrome first.
pub fn installed() -> Option<PathBuf> {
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
