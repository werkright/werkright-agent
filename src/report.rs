//! A failed form run the user may report to werkright. The report is made on this machine without the user's answers,
//! shown to them word for word, and sent only when they press the button.

use crate::person::{self, say};
use crate::{account, doctor};
use anyhow::{Result, bail};
use reqwest::Method;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};
use std::sync::{Mutex, PoisonError};

const MESSAGE_LIMIT: usize = 2000;
/// Shorter words of an answer ("no", "EU") say nothing about the person and would blank the message.
const WORD: usize = 3;
/// An answer with more words is a text, its single words ("the", "form") are common ones.
const SHORT: usize = 8;
const ROW: usize = 3;
/// A number with this many digits may be a phone number, a salary or a date.
const DIGITS: usize = 4;

#[derive(Clone, Serialize)]
pub struct Report {
    pub site: String,
    pub revision: i32,
    pub flow: String,
    pub page: String,
    pub kind: String,
    pub message: String,
    pub agent: &'static str,
    pub os: &'static str,
    pub browser: String,
}

/// The newest failed run of this process, never written to disk.
static LAST: Mutex<Option<Report>> = Mutex::new(None);

pub struct Failed<'a> {
    pub site: &'a str,
    pub revision: i32,
    pub flow: &'a str,
    pub input: &'a Value,
    pub kind: &'a str,
    pub message: &'a str,
}

pub fn keep(failed: &Failed) {
    let page = failed.input["job_url"].as_str().unwrap_or_default().split(['?', '#']).next().unwrap_or_default();
    let report = Report {
        site: failed.site.into(),
        revision: failed.revision,
        flow: failed.flow.into(),
        page: page.into(),
        kind: failed.kind.into(),
        message: scrub(failed.message, failed.input),
        agent: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
        browser: doctor::browser().and_then(|p| Some(p.file_stem()?.to_string_lossy().into_owned())).unwrap_or_default(),
    };
    *LAST.lock().unwrap_or_else(PoisonError::into_inner) = Some(report);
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
    let known = message.split_inclusive(char::is_whitespace).map(|part| {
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
    numbers(&hide(&known.collect::<String>(), &hidden)).chars().take(MESSAGE_LIMIT).collect()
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
pub async fn offer() -> Result<Value> {
    let Some(report) = LAST.lock().unwrap_or_else(PoisonError::into_inner).clone() else {
        bail!("no failed run to report since the agent started");
    };
    let shown = json!({
        say("Website", "Site"): report.site,
        say("Version der Anleitung", "Version of the instructions"): report.revision,
        say("Schritt", "Step"): report.flow,
        say("Seite", "Page"): report.page,
        say("Art des Fehlers", "Kind of error"): report.kind,
        say("Meldung", "Message"): report.message,
        say("Version des Agents", "Agent version"): report.agent,
        say("Betriebssystem", "Operating system"): report.os,
        "Browser": report.browser,
    });
    let title = format!("{} {}", say("Fehler melden bei", "Report a problem with"), report.site);
    let note = say(
        "Genau das geht an werkright, sobald du zustimmst. Deine Antworten und Dateien sind nicht dabei. Lies den Text trotzdem kurz durch.",
        "Exactly this goes to werkright once you agree. Your answers and files are not part of it. Still read the text before you send it.",
    );
    if !person::confirm(&title, note, &shown, say("Bericht senden", "Send report"), say("Nicht senden", "Do not send")).await.map_err(anyhow::Error::msg)? {
        return Ok(json!({ "result": "the user did not send the report" }));
    }
    account::call(Method::POST, "/flow-reports", Some(serde_json::to_value(&report)?)).await?;
    forget();
    Ok(json!({ "result": "report sent" }))
}
