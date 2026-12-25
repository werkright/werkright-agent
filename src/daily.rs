//! The daily run: what the user's assistant needs to work through a day alone, and what it leaves behind. The user's wishes,
//! the jobs already shown, the reports and the steps found in mail stay in the agent's folder on this machine.

use crate::account;
use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Local, NaiveDate, Utc};
use reqwest::Method;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::PathBuf;

/// Quiet days before a follow up is worth suggesting, a client decides faster than an employer.
const QUIET_FREELANCE: i64 = 7;
const QUIET_EMPLOYED: i64 = 14;
/// Messages after the application, more of them only annoy.
const FOLLOW_UPS: usize = 2;
/// An application this old without a word is over.
const GIVEN_UP: i64 = 60;
/// Yesterday's run at 18:00 and today's at 9:00 are both on time, two missed days are not.
const LATE_HOURS: i64 = 26;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// When the run that has not finished yet began.
    started: Option<DateTime<Utc>>,
    /// Jobs shown since, they count as seen once the run finished. A run that breaks off shows them again.
    shown: BTreeSet<i64>,
    seen: BTreeSet<i64>,
    finished: Option<Finished>,
    proposed: Vec<Proposal>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Finished {
    at: DateTime<Utc>,
    summary: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Proposal {
    number: u32,
    application: i64,
    at: String,
    kind: String,
    text: String,
    /// The hash of the mail's Message-ID, as the tracker keeps it.
    mail: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct Start {
    /// Only shows the last report and what waits for the user, to go through it with them. Begins no run.
    #[serde(default)]
    pub review: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct Profile {
    /// The whole text, Markdown. It replaces the one before, which is kept beside it once.
    pub text: String,
}

/// A step read from a mail, for the user to confirm.
#[derive(Deserialize, JsonSchema)]
pub struct Found {
    /// The application's id in the tracker.
    pub application: i64,
    /// The mail's Date header as RFC 3339 with offset.
    pub at: String,
    /// message_in, interview, offer or rejected.
    pub kind: String,
    /// One neutral sentence, no quote from the mail.
    pub text: String,
    /// The mail's Message-ID header. It is hashed on this machine, only the hash is kept.
    pub message_id: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct Done {
    /// One line: jobs read, drafts written, replies found, follow ups due. Zero is a good result too.
    pub summary: String,
    /// The report for the user, Markdown, as the guide `daily` describes it.
    pub report: String,
    /// Steps found in mail that are not in the tracker yet.
    #[serde(default)]
    pub proposals: Vec<Found>,
}

#[derive(Deserialize, JsonSchema)]
pub struct Decision {
    /// Numbers of the proposals the user confirmed, from `daily_start` or `daily_done`.
    #[serde(default)]
    pub accept: Vec<u32>,
    /// Numbers of the ones they say are wrong.
    #[serde(default)]
    pub decline: Vec<u32>,
}

fn folder() -> Result<PathBuf> {
    let folder = account::home()?.join("daily");
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

fn load() -> Result<State> {
    let path = folder()?.join("state.json");
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| format!("{} cannot be read, move it away to start over", path.display())),
        Err(_) => Ok(State::default()),
    }
}

fn save(state: &State) -> Result<()> {
    let folder = folder()?;
    // Written beside it and moved, a run killed while it writes must not lose the jobs already seen.
    let mut file = tempfile::NamedTempFile::new_in(&folder)?;
    serde_json::to_writer_pretty(&mut file, state)?;
    file.persist(folder.join("state.json"))?;
    Ok(())
}

/// The report of the run that finished at this time, one file a day.
fn report(at: &DateTime<Utc>) -> Result<PathBuf> {
    let folder = folder()?.join("reports");
    std::fs::create_dir_all(&folder)?;
    Ok(folder.join(format!("{}.md", at.with_timezone(&Local).format("%Y-%m-%d"))))
}

/// The jobs earlier runs showed, for a search that wants only new ones.
pub fn seen() -> Result<BTreeSet<i64>> {
    Ok(load()?.seen)
}

/// Notes jobs a search or an ad showed while a run is open.
pub fn shown(jobs: &[i64]) -> Result<()> {
    let mut state = load()?;
    if state.started.is_some() && !jobs.is_empty() {
        state.shown.extend(jobs);
        save(&state)?;
    }
    Ok(())
}

pub fn save_profile(profile: Profile) -> Result<String> {
    ensure!(!profile.text.trim().is_empty(), "the profile is empty");
    let path = folder()?.join("profile.md");
    if path.exists() {
        std::fs::copy(&path, path.with_extension("md.before"))?;
    }
    std::fs::write(&path, profile.text)?;
    Ok(format!("Saved on this machine as {}, the user can edit it there", path.display()))
}

fn kinds(a: &Value) -> impl Iterator<Item = (&str, &Value)> {
    a["timeline"].as_array().into_iter().flatten().map(|e| (e["kind"].as_str().unwrap_or_default(), e))
}

fn day(time: &str) -> Option<NaiveDate> {
    time.get(..10)?.parse().ok()
}

/// One application in a line: id, title, company, where, contract.
fn named(a: &Value) -> String {
    let text = |key: &str| a[key].as_str().unwrap_or_default();
    let place = [text("source"), text("contract")].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ");
    format!("{} | {} | {} | {place}", a["id"], text("title"), a["company"].as_str().unwrap_or("company not named")).replace('\n', " ")
}

async fn tracked() -> Result<Vec<Value>> {
    match account::call(Method::GET, "/applications", None).await? {
        Value::Array(all) => Ok(all),
        _ => bail!("the tracker gave no list"),
    }
}

/// The whole tracker as text, its JSON with every step is too long for an assistant to read.
pub async fn list() -> Result<String> {
    let mut out = String::from("id | title | company | where, contract | stage | applied | newest step\n");
    for a in tracked().await? {
        let step = kinds(&a).filter(|(k, _)| *k != "note").last().map(|(k, e)| format!("{k} {}", e["at"].as_str().and_then(|t| t.get(..10)).unwrap_or_default()));
        writeln!(out, "{} | {} | {} | {}", named(&a), a["status"].as_str().unwrap_or_default(), a["applied_at"].as_str().unwrap_or("-"), step.as_deref().unwrap_or("-"))?;
    }
    Ok(out)
}

pub async fn start(start: Start) -> Result<String> {
    let profile = std::fs::read_to_string(folder()?.join("profile.md")).unwrap_or_default();
    if profile.trim().is_empty() {
        bail!("there is no profile yet. Call guide with `daily`, ask the user what it lists under Setup and save the answers with daily_profile. An unattended run ends here");
    }
    let all = tracked().await?;
    let mut state = load()?;
    let today = Local::now().date_naive();
    let mut out = String::new();
    match (&state.finished, state.started) {
        (_, Some(began)) => writeln!(out, "The run of {} never finished, its jobs are shown again. Say so in the report.", began.with_timezone(&Local).format("%Y-%m-%d %H:%M"))?,
        (Some(last), None) => writeln!(out, "Last run {}: {}", last.at.with_timezone(&Local).format("%Y-%m-%d %H:%M"), last.summary)?,
        (None, None) => writeln!(out, "This is the first run.")?,
    }
    if start.review {
        let report = state.finished.as_ref().and_then(|f| std::fs::read_to_string(report(&f.at).ok()?).ok());
        writeln!(out, "\n<report>\n{}\n</report>", report.as_deref().unwrap_or("There is no report yet.").trim())?;
    } else {
        state.started = Some(Utc::now());
        state.shown.clear();
    }
    // A step the user added by hand meanwhile needs no answer any more.
    let known: BTreeSet<&str> = all.iter().flat_map(kinds).filter_map(|(_, e)| e["external_ref"].as_str()).collect();
    state.proposed.retain(|p| !known.contains(p.mail.as_str()));
    save(&state)?;

    writeln!(out, "\n<profile>\n{}\n</profile>", profile.trim())?;
    let open = |a: &&Value| matches!(a["status"].as_str(), Some("received" | "applied" | "in_contact" | "interviewing" | "offer"));
    let (mut due, mut over) = (Vec::new(), Vec::new());
    for a in all.iter().filter(open) {
        if let Some(on) = a["follow_up"].as_str().and_then(day) {
            if on <= today {
                due.push(format!("{} | the user set {on}", named(a)));
            }
            continue;
        }
        let Some(last) = kinds(a).filter(|(k, _)| *k != "note").last().and_then(|(_, e)| day(e["at"].as_str()?)) else { continue };
        let quiet = (today - last).num_days();
        let wait = if a["contract"] == "freelance" { QUIET_FREELANCE } else { QUIET_EMPLOYED };
        if a["status"] == "applied" && quiet >= GIVEN_UP {
            over.push(format!("{} | quiet for {quiet} days", named(a)));
        } else if a["status"] == "applied" && quiet >= wait && kinds(a).filter(|(k, _)| *k == "message_out").count() < FOLLOW_UPS {
            due.push(format!("{} | quiet for {quiet} days", named(a)));
        }
    }
    let drafts: Vec<String> = all.iter().filter(|a| a["status"] == "draft").map(named).collect();
    let waiting: Vec<String> = all.iter().filter(open).map(named).collect();
    let proposed: Vec<String> = state.proposed.iter().map(Proposal::line).collect();
    for (title, lines) in [
        ("Drafts the user has not decided on", drafts),
        ("Steps from mail the user has not confirmed", proposed),
        ("Follow ups due", due),
        ("No answer for two months, suggest to archive", over),
        ("Applications to look for in the mail, everything open", waiting),
    ] {
        writeln!(out, "\n{title}: {}", lines.len())?;
        lines.iter().try_for_each(|l| writeln!(out, "{l}"))?;
    }
    let before: BTreeSet<&str> = all.iter().filter(|a| !open(a)).filter_map(|a| a["company"].as_str()).collect();
    writeln!(out, "\nCompanies of finished applications: {}", before.into_iter().collect::<Vec<_>>().join("; "))?;
    if !start.review {
        write!(out, "\n{} jobs were shown in earlier runs, job_search with new_only leaves them out. Follow guide `daily`, and end with daily_done.", state.seen.len())?;
    }
    Ok(out)
}

impl Proposal {
    fn line(&self) -> String {
        format!("{} | application {} | {} | {} | {}", self.number, self.application, day(&self.at).map(|d| d.to_string()).unwrap_or_default(), self.kind, self.text)
    }
}

pub fn done(done: Done) -> Result<String> {
    let mut state = load()?;
    ensure!(state.started.is_some(), "no run is open, daily_start begins one");
    for found in &done.proposals {
        ensure!(["message_in", "interview", "offer", "rejected"].contains(&found.kind.as_str()), "{} is no kind of a proposal, use message_in, interview, offer or rejected", found.kind);
        DateTime::parse_from_rfc3339(&found.at).with_context(|| format!("{} is no RFC 3339 time", found.at))?;
    }
    for found in done.proposals {
        let mail = account::mail_ref(&found.message_id);
        if state.proposed.iter().all(|p| p.mail != mail) {
            let number = state.proposed.iter().map(|p| p.number).max().unwrap_or(0) + 1;
            state.proposed.push(Proposal { number, application: found.application, at: found.at, kind: found.kind, text: found.text, mail });
        }
    }
    let now = Utc::now();
    let path = report(&now)?;
    // A second run on a day adds to the first one's report.
    let before = std::fs::read_to_string(&path).map(|t| format!("{}\n\n", t.trim_end())).unwrap_or_default();
    std::fs::write(&path, format!("{before}{}\n", done.report.trim()))?;
    let shown = std::mem::take(&mut state.shown);
    state.seen.extend(shown);
    state.started = None;
    state.finished = Some(Finished { at: now, summary: done.summary.replace('\n', " ") });
    save(&state)?;
    let mut out = format!("Finished. The report is {}", path.display());
    if !state.proposed.is_empty() {
        write!(out, "\nWaiting for the user's word, daily_decide takes it:\n{}", state.proposed.iter().map(Proposal::line).collect::<Vec<_>>().join("\n"))?;
    }
    Ok(out)
}

pub async fn decide(decision: Decision) -> Result<String> {
    let mut state = load()?;
    if let Some(unknown) = decision.accept.iter().chain(&decision.decline).find(|n| state.proposed.iter().all(|p| p.number != **n)) {
        bail!("no proposal {unknown} is open");
    }
    for number in &decision.accept {
        let Some(p) = state.proposed.iter().find(|p| p.number == *number).cloned() else { continue };
        let step = json!([{ "at": p.at, "kind": p.kind, "text": p.text, "external_ref": p.mail }]);
        account::call(Method::POST, &format!("/applications/{}/events", p.application), Some(step)).await?;
        state.proposed.retain(|q| q.number != *number);
        save(&state)?;
    }
    state.proposed.retain(|p| !decision.decline.contains(&p.number));
    save(&state)?;
    Ok(format!("{} saved in the tracker, {} dropped, {} still open", decision.accept.len(), decision.decline.len(), state.proposed.len()))
}

/// For a scheduler: what the last run did, and whether it was on time.
pub fn check() -> Result<bool> {
    let state = load()?;
    let on_time = state.finished.as_ref().is_some_and(|f| Utc::now() - f.at < chrono::Duration::hours(LATE_HOURS));
    match &state.finished {
        Some(f) => println!("last finished {}: {}", f.at.with_timezone(&Local).format("%Y-%m-%d %H:%M"), f.summary),
        None => println!("no daily run has finished yet"),
    }
    if let Some(began) = state.started {
        println!("the run of {} did not finish", began.with_timezone(&Local).format("%Y-%m-%d %H:%M"));
    }
    Ok(on_time && state.started.is_none())
}
