//! Tells the user about a newer agent and how to get it, which depends on the channel this one came from. It never
//! replaces itself. Sources for every decision here are in the project's research on agent updates (2026-12-28).

use crate::account;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{Duration, SystemTime};

/// Written after apt, dnf and the AUR have the version.
const LATEST: &str = "https://packages.werkright.com/latest";
const TAP: &str = "https://raw.githubusercontent.com/werkright/homebrew-tap/HEAD/Formula/werkright.rb";
const BUCKET: &str = "https://raw.githubusercontent.com/werkright/scoop-bucket/HEAD/bucket/werkright.json";
pub const PAGE: &str = "https://werkright.com/get-agent";
const FILE: &str = "update.json";
const EVERY: Duration = Duration::from_secs(24 * 3600);
const PATIENCE: Duration = Duration::from_secs(3);

/// What the last look found.
#[derive(Default, Serialize, Deserialize)]
struct Seen {
    latest: String,
    checked: u64,
}

fn off() -> bool {
    std::env::var_os("WERKRIGHT_NO_UPDATE_CHECK").is_some()
}

fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn read() -> Seen {
    account::home().ok().and_then(|h| std::fs::read(h.join(FILE)).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Asks for the newest version once a day. A look that failed waits a day too, a computer without network would ask at every start.
pub async fn look() {
    let seen = read();
    if off() || now().saturating_sub(seen.checked) < EVERY.as_secs() {
        return;
    }
    let latest = newest().await.unwrap_or(seen.latest);
    if let (Ok(home), Ok(text)) = (account::home(), serde_json::to_vec(&Seen { latest, checked: now() })) {
        let _ = std::fs::write(home.join(FILE), text);
    }
}

/// The version the user's own channel has. Homebrew and Scoop take a release over hours later, telling of it before
/// that is the most common complaint about such notices.
async fn newest() -> Option<String> {
    let address = match channel().as_str() {
        "brew" => TAP,
        "scoop" => BUCKET,
        _ => LATEST,
    };
    let answer = account::CLIENT.get(address).timeout(PATIENCE).send().await.ok()?.error_for_status().ok()?;
    let text = answer.text().await.ok()?;
    // `version "0.1.24"`, `"version": "0.1.24"` or the number alone.
    let version = text.lines().find(|l| l.contains("version") || parts(l.trim()).is_some())?.trim().trim_start_matches("\"version\":").trim_start_matches("version").trim_matches(|c: char| !c.is_ascii_digit());
    parts(version).map(|_| version.to_string())
}

fn parts(version: &str) -> Option<[u32; 3]> {
    let mut numbers = version.split('.').map(|n| n.parse().ok());
    let all = [numbers.next()??, numbers.next()??, numbers.next()??];
    numbers.next().is_none().then_some(all)
}

/// The newer version, when the last look found one.
pub fn newer() -> Option<String> {
    let latest = read().latest;
    (!off() && parts(&latest)? > parts(env!("CARGO_PKG_VERSION"))?).then_some(latest)
}

/// A plain sentence on the newer version and how to get it.
pub fn notice() -> Option<String> {
    let how = match command(&channel()) {
        Some(command) if cfg!(windows) => format!("To update close the assistant, run `{command}` in a terminal and start it again"),
        Some(command) => format!("To update run `{command}` in a terminal and restart the assistant"),
        None => format!("The new one is at {PAGE}"),
    };
    newer().map(|latest| format!("werkright {latest} is available, this is {}. {how}.", env!("CARGO_PKG_VERSION")))
}

/// Named by the bundle or the package, else told from where the program lies.
fn channel() -> String {
    if let Ok(name) = std::env::var("WERKRIGHT_CHANNEL") {
        return name;
    }
    let path = std::env::current_exe().and_then(std::fs::canonicalize).unwrap_or_default().to_string_lossy().replace('\\', "/").to_lowercase();
    if path == "/usr/bin/werkright" {
        return std::fs::read_to_string("/usr/share/werkright/channel").unwrap_or_default().trim().to_string();
    }
    let known = [("/cellar/werkright/", "brew"), ("/scoop/apps/", "scoop")];
    known.iter().find(|(part, _)| path.contains(part)).map(|(_, name)| name.to_string()).unwrap_or_default()
}

/// The lists of the package managers can be days old, so each command renews them first. None where only the page helps,
/// on Claude Desktop and with winget, whose review takes days.
fn command(channel: &str) -> Option<&'static str> {
    let exists = |file: &str| Path::new(file).exists();
    match channel {
        "brew" => Some("brew update && brew upgrade werkright"),
        "scoop" => Some("scoop update; scoop update werkright"),
        "aur" => Some("yay -Syu"),
        "apt" if exists("/etc/apt/sources.list.d/werkright.sources") => Some("sudo apt update && sudo apt install --only-upgrade werkright"),
        "dnf" if exists("/usr/bin/dnf") && !exists("/run/ostree-booted") => Some("sudo dnf upgrade --refresh werkright"),
        _ => None,
    }
}
