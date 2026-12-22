//! Running a site's flows on this machine: fetched signed from werkright.com one site at a time, checked against the
//! pinned key, run by sitedriver in a browser profile of its own.

use crate::person::Person;
use crate::{account, doctor};
use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use chrono::{DateTime, Utc};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::Deserialize;
use serde_json::{Value, json};
use sitedriver::chrome::{Chrome, Config};
use sitedriver::journal::Journaling;
use sitedriver::runner::Site;
use sitedriver::runtime::{Host, Tidy};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::rc::Rc;
use tokio::sync::Mutex;

/// The public half of werkright's signing key. `WERKRIGHT_FLOWS_KEY` replaces it for a local API.
const KEY: &str = "lT1CbrpR93G+4DindqoPBXX7QID9vb6tnVR+KyelGq8=";
const CONTEXT: &[u8] = b"werkright-flows-v1\n";
/// An answer older than this is a replayed one. Leaves room for a clock that is off.
const MAX_AGE_MINUTES: i64 = 60;

/// One browser profile, so one run at a time.
static RUNNING: Mutex<()> = Mutex::const_new(());

#[derive(Deserialize)]
struct Signed {
    payload: String,
    signature: String,
}

#[derive(Deserialize)]
struct Payload {
    site: String,
    issued_at: DateTime<Utc>,
    manifest: String,
    files: BTreeMap<String, String>,
}

/// The payload when werkright signed it, just now and for this host.
fn verify(signed: &Signed, host: &str) -> Result<Payload> {
    let key = std::env::var("WERKRIGHT_FLOWS_KEY").unwrap_or_else(|_| KEY.into());
    let key: [u8; 32] = BASE64.decode(key)?.try_into().ok().context("the flows key has 32 bytes")?;
    let signature = Signature::from_slice(&BASE64.decode(&signed.signature)?)?;
    VerifyingKey::from_bytes(&key)?
        .verify_strict(&[CONTEXT, signed.payload.as_bytes()].concat(), &signature)
        .context("the site flows are not signed by werkright, nothing was run")?;
    let payload: Payload = serde_json::from_str(&signed.payload)?;
    ensure!((Utc::now() - payload.issued_at).num_minutes().abs() <= MAX_AGE_MINUTES, "the site flows are outdated, or this machine's clock is wrong");
    let site = sitedriver::parse(&payload.manifest)?.site;
    let hosts = site.get("hosts").and_then(Value::as_array).into_iter().flatten().chain(site.get("domain")).filter_map(Value::as_str);
    let covered = hosts.into_iter().any(|h| host == h || host.strip_suffix(h).is_some_and(|rest| rest.ends_with('.')));
    ensure!(covered, "werkright answered with the flows of {} for {host}", payload.site);
    Ok(payload)
}

/// Runs `flow` of the site `url` belongs to with `input`.
pub async fn run(flow: &str, url: &str, input: Value, dry_run: bool) -> Result<Value> {
    let _one = RUNNING.try_lock().context("another run is using the werkright browser, wait until it is done")?;
    let url = reqwest::Url::parse(url).with_context(|| format!("not a web address: {url}"))?;
    let host = url.host_str().context("the address has no host")?.to_string();
    let Some(answer) = account::find(&format!("/flows?host={host}")).await? else {
        bail!("werkright has no flows for {host} yet. Give the user the link, they apply by hand");
    };
    let payload = verify(&serde_json::from_value(answer)?, &host)?;
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("site.yml"), &payload.manifest)?;
    for (name, text) in &payload.files {
        ensure!(Path::new(name).file_name().is_some_and(|n| n == name.as_str()), "bad file name {name}");
        std::fs::write(dir.path().join(name), text)?;
    }
    let (flow, site) = (flow.to_string(), payload.site);
    // The engine's types stay on one thread.
    tokio::task::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        tokio::task::LocalSet::new().block_on(&runtime, on_this_thread(dir.path(), &flow, site, input, dry_run))
    })
    .await?
}

async fn on_this_thread(dir: &Path, flow: &str, name: String, input: Value, dry_run: bool) -> Result<Value> {
    let site = Site::load(&dir.join("site.yml"), flow).with_context(|| format!("{name} has no flow {flow}"))?;
    let mut config = Config::from_env()?;
    config.chrome = doctor::browser().context("no Chrome, Edge, Brave or Chromium found on this machine")?;
    config.profile_dir = account::home()?.join("browser");
    config.display = std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into());
    let shared = site.shared(Rc::new(Tidy), Some(Rc::new(Chrome::new(config))))?;
    let host = Host::new(shared.clone(), HashSet::new(), Journaling::Off);
    let person = Rc::new(Person { site: name.clone(), dry_run, ..Person::default() });
    host.set_human(person.clone());
    host.set_dry_run(dry_run);
    let outcome = site.run_on(host, &input).await;
    if let Some(browser) = &shared.browser {
        browser.close().await;
    }
    let outcome = outcome?;
    match outcome.result {
        Ok(_) => {}
        Err(f) if f.kind == "DryRun" => return Ok(json!({ "site": name, "result": "dry run passed, nothing was sent" })),
        Err(f) if flow == "signed_in" && f.kind == "AssertFailed" => return Ok(json!({ "site": name, "result": "not signed in" })),
        Err(f) if person.approved.get() && !dry_run => {
            bail!("{}: {}. The user had already approved, so it may have been sent. Check the site or the mailbox, do not run it again before that", f.kind, f.message)
        }
        Err(f) => bail!("{}: {}. Nothing was sent", f.kind, f.message),
    }
    let records: Vec<Value> = outcome.records.into_iter().map(|(kind, record)| json!({ "type": kind, "record": record })).collect();
    Ok(json!({ "site": name, "result": "done", "records": records }))
}
