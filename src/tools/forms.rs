//! Reading, filling and sending a site's form, and what the assistant hands over for it.

use crate::account;
use crate::browser::flows::{self, Order};
use crate::browser::record::State;
use crate::browser::runs;
use crate::texts::texts;
use crate::tools::{daily, plan, report};
use anyhow::{Result, bail, ensure};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Deserialize, JsonSchema)]
pub struct SiteUrl {
    /// Any address on the site. Where every employer has accounts of its own (Workday, SuccessFactors), the job's number on
    /// werkright or its page.
    pub url: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct JobUrl {
    /// The job on werkright, its number or its page there. That also finds the form of a company with its own domain.
    /// Else the job's page on the site that takes the application.
    pub job: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct Apply {
    /// As for `job_questions`.
    pub job: String,
    /// Field id from `job_questions` to the answer, for a choice one of its options, several options of a `multiple`
    /// question one per line, a date as 2027-02-01.
    pub answers: BTreeMap<String, String>,
    /// File field id from `job_questions` to the absolute path of the file on this machine, for a `multiple` field one
    /// path per line.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    /// Fills the form and shows it to the user, but never sends it.
    #[serde(default)]
    pub dry_run: bool,
    /// Applies to a job that was applied to before. Only after the user was told so and still wants it.
    #[serde(default)]
    pub again: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct SiteForm {
    /// As for `site_profile`.
    pub url: String,
    /// Field id to the new value, for a choice one of its options, several options of a `multiple` field one per line, a
    /// date as 2027-02-01.
    #[serde(default)]
    pub values: BTreeMap<String, String>,
    /// File field id to the absolute path of the file on this machine, for a `multiple` field one path per line.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    /// Shows the user what would be sent, but never sends it.
    #[serde(default)]
    pub dry_run: bool,
}

/// The files, or why one of them does not go out.
fn ready(files: BTreeMap<String, String>) -> Result<BTreeMap<String, String>> {
    let home = account::home()?.canonicalize()?;
    for path in files.values().flat_map(|paths| paths.lines()).map(str::trim).filter(|p| !p.is_empty()) {
        ensure!(Path::new(path).is_absolute() && Path::new(path).is_file(), "no such file, or no absolute path: {path}");
        let real = Path::new(path).canonicalize()?;
        let secret = real.starts_with(&home) || real.components().any(|c| [".ssh", ".gnupg", ".aws", ".kube"].iter().any(|s| c.as_os_str() == *s));
        ensure!(!secret, "{path} lies in a folder for keys and settings, no form gets files from there");
    }
    Ok(files)
}

/// Runs a flow in the background and keeps a failure for a report.
async fn run(tool: &'static str, order: Order, stopped: impl Future<Output = ()>) -> Result<String> {
    let counted = order.counted;
    runs::start(tool, texts().agent_title.into(), stopped, move |page| async move {
        if counted {
            plan::admit_apply().await?;
        }
        let ended = flows::run(order, page.clone()).await?;
        if let (Some(place), State::NotSent) = (ended.reserved, ended.state) {
            plan::release_apply(place).await;
        }
        match &ended.broken {
            Some(broken) => report::failed(broken, page),
            None => {
                report::forget();
                if page.open() {
                    tokio::spawn(async move { report::consent(&page).await });
                }
            }
        }
        Ok(serde_json::to_string_pretty(&ended.result?)?)
    })
    .await
}

/// A flow that only reads, or in which the person does everything by hand.
pub async fn read(tool: &'static str, flow: &'static str, target: String, stopped: impl Future<Output = ()>) -> Result<String> {
    run(tool, Order { flow, target, input: json!({}), dry_run: false, again: false, counted: false }, stopped).await
}

/// The daily run is alone with strangers' mail and ads, so the ban on sending is no matter of the guide's words only.
fn allowed(dry_run: bool) -> Result<()> {
    if !dry_run && daily::running() {
        bail!("a daily run is open and sends nothing. End it with daily_done, then the user can approve this");
    }
    Ok(())
}

pub async fn apply(apply: Apply, stopped: impl Future<Output = ()>) -> Result<String> {
    let Apply { job, answers, files, dry_run, again } = apply;
    allowed(dry_run)?;
    let input = json!({ "answers": answers, "files": ready(files)? });
    run("job_apply", Order { flow: "apply", target: job, input, dry_run, again, counted: !dry_run }, stopped).await
}

/// A form of the site itself, `key` is what the flow calls the values.
pub async fn send(tool: &'static str, flow: &'static str, key: &str, form: SiteForm, stopped: impl Future<Output = ()>) -> Result<String> {
    let SiteForm { url, values, files, dry_run } = form;
    allowed(dry_run)?;
    let mut input: Value = json!({ "files": ready(files)? });
    input[key] = json!(values);
    run(tool, Order { flow, target: url, input, dry_run, again: false, counted: false }, stopped).await
}
