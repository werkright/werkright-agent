//! What the agent needs on this machine: a Chromium browser and the werkright account.

use crate::{account, browser};
use schemars::JsonSchema;
use serde::Serialize;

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
        checks: vec![chrome(), signed_in()],
    }
}

fn signed_in() -> Check {
    let ok = account::signed_in();
    Check { name: "account".into(), ok, detail: if ok { "signed in".into() } else { "not signed in, run `werkright login`".into() } }
}

fn chrome() -> Check {
    let found = browser::installed();
    Check {
        name: "browser".into(),
        ok: found.is_some(),
        detail: found.map_or("no Chrome, Edge, Brave or Chromium found, the agent runs one with a profile of its own".into(), |p| p.display().to_string()),
    }
}
