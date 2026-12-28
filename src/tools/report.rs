//! A failed form run the user may report to werkright. The report is made on this machine without the user's answers,
//! shown to them word for word, and sent only when they press the button. Who agreed to it once sends later ones on their
//! own, those carry neither the page nor the message.

use crate::browser::flows::Broken;
use crate::browser::page::{self, Page};
use crate::browser::runs;
use crate::texts::texts;
use crate::{account, browser};
use anyhow::{Context, Result, bail};
use reqwest::Method;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

const ANSWER_WAIT: Duration = Duration::from_secs(900);
const MESSAGE_LIMIT: usize = 2000;
/// Shorter words of an answer ("no", "EU") say nothing about the person and would blank the message.
const WORD: usize = 3;
/// An answer with more words is a text, its single words ("the", "form") are common ones.
const SHORT: usize = 8;
const ROW: usize = 3;
/// A number with this many digits may be a phone number, a salary or a date.
const DIGITS: usize = 4;
const STACK_LINES: usize = 12;
/// Holds `on` or `off` once the person was asked about automatic reports.
const CHOICE: &str = "reports";

#[derive(Clone, Serialize)]
pub struct Report {
    pub site: String,
    pub revision: i32,
    pub flow: String,
    pub page: String,
    pub kind: String,
    pub message: String,
    /// The last steps before the failure, one per line, the values left out.
    pub steps: String,
    /// Where in werkright's own flow it failed.
    pub stack: String,
    pub agent: &'static str,
    pub os: &'static str,
    pub browser: String,
}

/// The newest failed run of this process, never written to disk.
static LAST: Mutex<Option<Report>> = Mutex::new(None);

fn keep(failed: &Broken) -> Report {
    let page = failed.input["job_url"].as_str().unwrap_or_default().split(['?', '#']).next().unwrap_or_default();
    let report = Report {
        site: failed.site.clone(),
        revision: failed.revision,
        flow: failed.flow.into(),
        page: page.into(),
        kind: failed.failure.kind.clone(),
        message: scrub(&failed.failure.message, &failed.input),
        steps: steps(failed),
        stack: stack(&failed.trace.stack),
        agent: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
        browser: browser::installed().and_then(|p| Some(p.file_stem()?.to_string_lossy().into_owned())).unwrap_or_default(),
    };
    *LAST.lock().unwrap_or_else(PoisonError::into_inner) = Some(report.clone());
    report
}

fn steps(failed: &Broken) -> String {
    let hidden = answers(&failed.input);
    let line = |s: &sitedriver::runtime::Step| {
        let on = hide(&foreign(&s.on), &hidden);
        format!("{} {on} {} ms{}", s.call, s.ms, if s.failed { ", failed" } else { "" })
    };
    failed.trace.steps.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// Only the places, an engine that puts the message before them would bring the answers back in.
fn stack(stack: &str) -> String {
    stack.lines().map(str::trim).filter(|l| l.starts_with("at ")).take(STACK_LINES).collect::<Vec<_>>().join("\n")
}

/// Whether the person wants reports sent on their own. None until they were asked.
fn choice() -> Option<bool> {
    match std::fs::read_to_string(account::home().ok()?.join(CHOICE)).ok()?.trim() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

pub fn choose(on: bool) -> Result<()> {
    let home = account::home()?;
    std::fs::create_dir_all(&home)?;
    std::fs::write(home.join(CHOICE), if on { "on" } else { "off" }).context("the choice could not be saved")
}

/// Keeps a failure, and offers the report on the page that shows it. The assistant gets its answer without waiting for that.
pub fn failed(failed: &Broken, page: Arc<Page>) {
    let report = keep(failed);
    if choice() == Some(true) {
        tokio::spawn(async move {
            // Only what cannot hold anything the scrubbing missed.
            let short = Report { page: String::new(), message: String::new(), ..report };
            if let Err(e) = send(&short).await {
                eprintln!("the report was not sent: {e:#}");
            }
        });
        return;
    }
    // A form that was only read has no page open, then the assistant offers it.
    if page.open() {
        // Whether something was sent matters more than the report, so that stays on the page.
        let (title, said) = page.ended();
        tokio::spawn(async move {
            if let Err(e) = ask(&page, title, said, report).await {
                eprintln!("the report was not sent: {e:#}");
            }
        });
    }
}

async fn send(report: &Report) -> Result<()> {
    account::call(Method::POST, "/flow-reports", Some(serde_json::to_value(report)?)).await?;
    Ok(())
}

/// Shows the report below `above` and sends it when the person agrees. The first time it also asks about later ones.
async fn ask(page: &Arc<Page>, title: String, above: String, report: Report) -> Result<bool> {
    let shown = [
        (texts().site, report.site.clone()),
        (texts().instructions, report.revision.to_string()),
        (texts().step, report.flow.clone()),
        (texts().page, report.page.clone()),
        (texts().kind, report.kind.clone()),
        (texts().message, report.message.clone()),
        (texts().steps, report.steps.clone()),
        (texts().stack, report.stack.clone()),
        (texts().agent, report.agent.into()),
        (texts().system, report.os.into()),
        ("Browser", report.browser.clone()),
    ];
    let body = above.clone() + &page::strong(texts().report_note) + &page::values(shown.into_iter(), None);
    if !page.ask(title, body, texts().report_send, texts().report_keep, ANSWER_WAIT).await.map_err(anyhow::Error::msg)? {
        page.end(texts().report_not_sent, above);
        return Ok(false);
    }
    if let Err(e) = send(&report).await {
        page.end(texts().report_not_sent, above);
        return Err(e);
    }
    forget();
    page.end(texts().report_sent, above);
    consent(page).await;
    Ok(true)
}

/// Asks once, below what the page says at its end, whether later failures may be reported on their own.
pub async fn consent(page: &Arc<Page>) {
    if choice().is_some() {
        return;
    }
    let (title, said) = page.ended();
    let answer = page.ask(title.clone(), said.clone() + &page::line(texts().report_always), texts().report_always_yes, texts().report_always_no, ANSWER_WAIT).await;
    page.end(&title, said);
    if let Ok(yes) = answer
        && let Err(e) = choose(yes)
    {
        eprintln!("{e:#}");
    }
}

pub fn forget() {
    *LAST.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Words in lower case, a word is a run of letters and digits.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// The message without what the user entered: every word of a short answer or a file name, every three words in a row
/// of a longer text, and all addresses, mail addresses, paths and longer numbers.
fn scrub(message: &str, input: &Value) -> String {
    numbers(&hide(&foreign(message), &answers(input))).chars().take(MESSAGE_LIMIT).collect()
}

/// The words the person entered, and the name of their account on this machine.
fn answers(input: &Value) -> HashSet<Vec<String>> {
    let mut hidden: HashSet<Vec<String>> = HashSet::new();
    let given = ["answers", "changes", "files"].iter().flat_map(|key| input[*key].as_object().into_iter().flatten()).filter_map(|(_, v)| v.as_str());
    let home = dirs::home_dir().and_then(|h| Some(h.file_name()?.to_string_lossy().into_owned()));
    for value in given.map(str::to_string).chain(home) {
        let words = words(&value);
        if words.len() > SHORT {
            hidden.extend(words.windows(ROW).map(<[String]>::to_vec));
            continue;
        }
        hidden.extend(words.iter().filter(|w| w.chars().count() >= WORD).map(|w| vec![w.clone()]));
        if words.len() > 1 {
            hidden.insert(words);
        }
    }
    hidden
}

/// `text` without addresses, mail addresses and paths.
pub fn foreign(text: &str) -> String {
    let known = text.split_inclusive(char::is_whitespace).map(|part| {
        let bare = part.trim_end();
        let kind = if bare.contains("://") || bare.contains("www.") {
            "[address]"
        } else if bare.contains('@') {
            "[mail]"
        } else if bare.matches(['/', '\\']).count() > 1 {
            "[path]"
        } else {
            bare
        };
        kind.to_string() + &part[bare.len()..]
    });
    known.collect()
}

/// `text` with every row of words in `hidden` replaced.
fn hide(text: &str, hidden: &HashSet<Vec<String>>) -> String {
    let mut spans = Vec::new();
    let mut start = None;
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (c.is_alphanumeric(), start) {
            (true, None) => start = Some(at),
            (false, Some(from)) => {
                spans.push(from..at);
                start = None;
            }
            _ => {}
        }
    }
    let all: Vec<String> = spans.iter().map(|s| text[s.clone()].to_lowercase()).collect();
    let mut covered = vec![false; all.len()];
    for size in hidden.iter().map(Vec::len).collect::<BTreeSet<_>>() {
        for (at, row) in all.windows(size).enumerate() {
            if hidden.contains(row) {
                covered[at..at + size].fill(true);
            }
        }
    }
    let mut out = String::new();
    let mut done = 0;
    for (span, _) in spans.iter().zip(&covered).filter(|(_, covered)| **covered) {
        out.push_str(&text[done..span.start]);
        out.push_str("[answer]");
        done = span.end;
    }
    out + &text[done..]
}

/// Numbers written with spaces, dots, dashes, slashes or brackets count as one.
fn numbers(text: &str) -> String {
    let mut out = String::new();
    let mut run = String::new();
    for c in text.chars().chain(['\0']) {
        if c.is_ascii_digit() || (!run.is_empty() && " .,-/()+:".contains(c)) || (run.is_empty() && c == '+') {
            run.push(c);
            continue;
        }
        let number = run.trim_end_matches(|c: char| !c.is_ascii_digit());
        if number.chars().filter(char::is_ascii_digit).count() >= DIGITS {
            out.push_str("[number]");
            out.push_str(&run[number.len()..]);
        } else {
            out.push_str(&run);
        }
        run.clear();
        out.push(c);
    }
    out.pop();
    out
}

/// Shows the newest report and sends it when the user agrees.
pub async fn offer(stopped: impl Future<Output = ()>) -> Result<String> {
    let Some(report) = LAST.lock().unwrap_or_else(PoisonError::into_inner).clone() else {
        bail!("no failed run to report since the agent started");
    };
    let title = format!("{} {}", texts().report_for, report.site);
    runs::start("report_problem", title.clone(), stopped, move |page| async move {
        let sent = ask(&page, title, String::new(), report).await?;
        Ok(if sent { "report sent" } else { "the user did not send the report" }.into())
    })
    .await
}
