//! What the agent needs on this machine: a Chromium browser and the werkright account.

use crate::{account, browser, update};
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Debug, Serialize, JsonSchema)]
pub struct Report {
    pub agent: String,
    /// A newer version and how the user gets it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update: Option<String>,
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

pub async fn diagnose() -> Report {
    update::look().await;
    Report { agent: env!("CARGO_PKG_VERSION").into(), update: update::notice(), spec_format: sitedriver::FORMAT.into(), checks: vec![chrome(), signed_in().await] }
}

async fn signed_in() -> Check {
    let (ok, detail) = match account::check().await {
        Ok(()) => (true, "signed in".into()),
        Err(e) => (false, format!("{e:#}")),
    };
    Check { name: "account".into(), ok, detail }
}

fn chrome() -> Check {
    let found = browser::installed();
    Check {
        name: "browser".into(),
        ok: found.is_some(),
        detail: found.map_or("no Chrome, Edge, Brave or Chromium found, the agent runs one with a profile of its own".into(), |p| p.display().to_string()),
    }
}
