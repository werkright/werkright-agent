//! The daily run: what the user's assistant needs to work through a day alone, and what it leaves behind. The user's wishes,
//! the jobs already shown, the reports and the steps found in mail stay in the agent's folder on this machine.

use crate::account;
use crate::tools::applications::{day, kinds, named, tracked};
use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Local, NaiveDate, Utc};
use reqwest::Method;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fmt::Write;
use std::fs::File;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

/// Quiet days before a follow up is worth suggesting, a client decides faster than an employer.
const QUIET_FREELANCE: i64 = 7;
const QUIET_EMPLOYED: i64 = 14;
/// Messages after the application, more of them only annoy.
const FOLLOW_UPS: usize = 2;
/// An application this old without a word is over.
const GIVEN_UP: i64 = 60;
/// Yesterday's run at 18:00 and today's at 9:00 are both on time, two missed days are not.
const LATE_HOURS: i64 = 26;

#[derive(Clone, Default, Serialize, Deserialize)]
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
    kind: Reply,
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

#[derive(Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    /// Any answer that is none of the others.
    MessageIn,
    Interview,
    Offer,
    Rejected,
}

/// A step read from a mail, for the user to confirm.
#[derive(Deserialize, JsonSchema)]
pub struct Found {
    /// The application's id in the tracker.
    pub application: i64,
    /// The mail's Date header as RFC 3339 with offset.
    pub at: String,
    pub kind: Reply,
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
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(State::default()),
        Err(e) => Err(e).with_context(|| path.display().to_string()),
    }
}

/// Changes the state, one at a time, also between two agents.
fn update<T>(change: impl FnOnce(&mut State) -> Result<T>) -> Result<T> {
    let lock = File::options().create(true).append(true).open(folder()?.join("state.lock"))?;
    lock.lock()?;
    let mut state = load()?;
    let done = change(&mut state)?;
    save(&state)?;
    Ok(done)
}

/// Set while this process does a daily run.
static RUNNING: AtomicBool = AtomicBool::new(false);

pub fn running() -> bool {
    RUNNING.load(Ordering::SeqCst)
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

/// Notes jobs a search showed while a run is open.
pub fn shown(jobs: &[i64]) {
    if jobs.is_empty() || !load().is_ok_and(|state| state.started.is_some()) {
        return;
    }
    let noted = update(|state| {
        state.shown.extend(jobs);
        Ok(())
    });
    if let Err(e) = noted {
        eprintln!("the jobs shown were not noted: {e:#}");
    }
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

/// Whether an application still waits for something.
fn open(a: &Value) -> bool {
    matches!(a["status"].as_str(), Some("received" | "applied" | "in_contact" | "interviewing" | "offer"))
}

fn section(out: &mut String, title: &str, lines: &[String]) -> Result<()> {
    writeln!(out, "\n{title}: {}", lines.len())?;
    lines.iter().try_for_each(|l| writeln!(out, "{l}"))?;
    Ok(())
}

/// What waits for the user in their tracker.
struct Points {
    drafts: Vec<String>,
    proposed: Vec<String>,
    due: Vec<String>,
    over: Vec<String>,
}

impl Points {
    fn of(all: &[Value], state: &State, today: NaiveDate) -> Self {
        let (mut due, mut over) = (Vec::new(), Vec::new());
        for a in all.iter().filter(|a| open(a)) {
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
        let drafts = all.iter().filter(|a| a["status"] == "draft").map(named).collect();
        Self { drafts, proposed: state.proposed.iter().map(Proposal::line).collect(), due, over }
    }

    fn write(&self, out: &mut String) -> Result<()> {
        section(out, "Drafts the user has not decided on", &self.drafts)?;
        section(out, "Steps from mail the user has not confirmed", &self.proposed)?;
        section(out, "Follow ups due", &self.due)?;
        section(out, "No answer for two months, suggest to archive", &self.over)
    }
}

/// The open points outside a daily run, also without its profile.
pub fn open_points(all: &[Value]) -> Result<String> {
    let mut out = String::new();
    Points::of(all, &load()?, Local::now().date_naive()).write(&mut out)?;
    Ok(out)
}

pub async fn start(start: Start) -> Result<String> {
    let profile = std::fs::read_to_string(folder()?.join("profile.md")).unwrap_or_default();
    if profile.trim().is_empty() {
        bail!("there is no profile yet. Call guide with `daily`, ask the user what it lists under Setup and save the answers with daily_profile. An unattended run ends here");
    }
    let all = tracked().await?;
    // A step the user added by hand meanwhile needs no answer any more.
    let known: BTreeSet<&str> = all.iter().flat_map(kinds).filter_map(|(_, e)| e["external_ref"].as_str()).collect();
    let (before, state) = update(|state| {
        let before = (state.finished.clone(), state.started);
        if !start.review {
            state.started = Some(Utc::now());
            state.shown.clear();
        }
        state.proposed.retain(|p| !known.contains(p.mail.as_str()));
        Ok((before, state.clone()))
    })?;
    if !start.review {
        RUNNING.store(true, Ordering::SeqCst);
    }
    let mut out = String::new();
    match &before {
        (_, Some(began)) => writeln!(out, "The run of {} never finished, its jobs are shown again. Say so in the report.", began.with_timezone(&Local).format("%Y-%m-%d %H:%M"))?,
        (Some(last), None) => writeln!(out, "Last run {}: {}", last.at.with_timezone(&Local).format("%Y-%m-%d %H:%M"), last.summary)?,
        (None, None) => writeln!(out, "This is the first run.")?,
    }
    if start.review {
        let report = state.finished.as_ref().and_then(|f| std::fs::read_to_string(report(&f.at).ok()?).ok());
        writeln!(out, "\n<report>\n{}\n</report>", report.as_deref().unwrap_or("There is no report yet.").trim())?;
    }

    writeln!(out, "\n<profile>\n{}\n</profile>", profile.trim())?;
    let points = Points::of(&all, &state, Local::now().date_naive());
    points.write(&mut out)?;
    let waiting: Vec<String> = all.iter().filter(|a| open(a)).map(named).collect();
    section(&mut out, "Applications to look for in the mail, everything open", &waiting)?;
    let before: BTreeSet<&str> = all.iter().filter(|a| !open(a)).filter_map(|a| a["company"].as_str()).collect();
    writeln!(out, "\nCompanies of finished applications: {}", before.into_iter().collect::<Vec<_>>().join("; "))?;
    if !start.review {
        write!(out, "\n{} jobs were shown in earlier runs, job_search with new_only leaves them out. Follow guide `daily`, and end with daily_done.", state.seen.len())?;
    }
    Ok(out)
}

/// The word the tracker uses.
fn name(kind: &Reply) -> String {
    json!(kind).as_str().unwrap_or_default().to_string()
}

impl Proposal {
    fn line(&self) -> String {
        format!("{} | application {} | {} | {} | {}", self.number, self.application, day(&self.at).map(|d| d.to_string()).unwrap_or_default(), name(&self.kind), self.text)
    }
}

pub fn done(done: Done) -> Result<String> {
    for found in &done.proposals {
        DateTime::parse_from_rfc3339(&found.at).with_context(|| format!("{} is no RFC 3339 time", found.at))?;
    }
    let (path, proposed) = update(|state| {
        ensure!(state.started.is_some(), "no run is open, daily_start begins one");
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
        Ok((path, state.proposed.iter().map(Proposal::line).collect::<Vec<_>>()))
    })?;
    RUNNING.store(false, Ordering::SeqCst);
    let mut out = format!("Finished. The report is {}", path.display());
    if !proposed.is_empty() {
        write!(out, "\nWaiting for the user's word, daily_decide takes it:\n{}", proposed.join("\n"))?;
    }
    Ok(out)
}

pub async fn decide(decision: Decision) -> Result<String> {
    let open = load()?.proposed;
    if let Some(unknown) = decision.accept.iter().chain(&decision.decline).find(|n| open.iter().all(|p| p.number != **n)) {
        bail!("no proposal {unknown} is open");
    }
    let settle = |number: u32| {
        update(|state| {
            state.proposed.retain(|p| p.number != number);
            Ok(state.proposed.len())
        })
    };
    let mut left = open.len();
    for p in open.iter().filter(|p| decision.accept.contains(&p.number)) {
        let step = json!([{ "at": p.at, "kind": p.kind, "text": p.text, "external_ref": p.mail }]);
        account::call(Method::POST, &format!("/applications/{}/events", p.application), Some(step)).await?;
        left = settle(p.number)?;
    }
    for number in &decision.decline {
        left = settle(*number)?;
    }
    Ok(format!("{} saved in the tracker, {} dropped, {left} still open", decision.accept.len(), decision.decline.len()))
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
