//! Ideas in both directions: what would make werkright better, sent to us only when the user presses the button, and what
//! the user could do next, from their tracker and saved searches.

use crate::account;
use crate::browser::page::{self, Page};
use crate::browser::runs;
use crate::texts::{locale, texts};
use crate::tools::applications::tracked;
use crate::tools::{daily, report};
use anyhow::{Result, ensure};
use reqwest::Method;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt::Write;
use std::sync::Arc;
use std::time::Duration;

const ANSWER_WAIT: Duration = Duration::from_secs(900);
/// Longer than this is no idea but a document, and nobody reads it before pressing the button.
const LIMIT: usize = 1000;

#[derive(Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum About {
    /// Searching, filters and the order of the results.
    Search,
    /// Ads read wrong, missing employers, pay.
    JobData,
    /// Forms, accounts and the approval page.
    Applying,
    Tracker,
    /// These tools, their answers and guides.
    Assistant,
    Other,
}

#[derive(Deserialize, JsonSchema)]
pub struct Suggestion {
    pub about: About,
    /// In the user's language, one to three sentences: what they wanted to do, what was missing and what would help. No name,
    /// no employer of theirs, nothing from their CV, their mail or their answers.
    pub text: String,
}

/// Shows the idea word for word and sends it when the user agrees.
pub async fn improvement(idea: Suggestion, stopped: impl Future<Output = ()>) -> Result<String> {
    let text = report::foreign(idea.text.trim());
    ensure!(!text.is_empty(), "the suggestion is empty");
    ensure!(text.chars().count() <= LIMIT, "at most {LIMIT} characters, the user reads it before they send it");
    let title = texts().idea_title.to_string();
    runs::start("suggest_improvement", title.clone(), stopped, move |page| async move {
        let sent = ask(&page, title, idea.about, text).await?;
        Ok(if sent { "suggestion sent" } else { "the user did not send the suggestion, do not offer it again" }.into())
    })
    .await
}

async fn ask(page: &Arc<Page>, title: String, about: About, text: String) -> Result<bool> {
    let body = page::strong(texts().idea_note) + &page::values([(texts().message, text.clone())].into_iter(), None);
    if !page.ask(title, body, texts().idea_send, texts().report_keep, ANSWER_WAIT).await.map_err(anyhow::Error::msg)? {
        page.end(texts().idea_not_sent, String::new());
        return Ok(false);
    }
    let sent = account::call(Method::POST, "/suggestions", Some(json!({ "about": about, "text": text, "agent": env!("CARGO_PKG_VERSION") }))).await;
    page.end(if sent.is_ok() { texts().idea_sent } else { texts().idea_not_sent }, String::new());
    sent.map(|_| true)
}

/// What is open for the user today. Everything here is theirs to decide.
pub async fn next_steps() -> Result<String> {
    let all = tracked().await?;
    let mut out = daily::open_points(&all)?;
    let news = account::call(Method::GET, "/news", None).await?;
    let searches = news.as_array().map(Vec::as_slice).unwrap_or_default();
    writeln!(out, "\nSaved searches with new jobs: {}", searches.len())?;
    for s in searches {
        let text = |key: &str| s[key].as_str().unwrap_or_default();
        let list = match (locale(), text("path")) {
            ("de", "/freelance") => "de/projekte",
            ("de", _) => "de/stellen",
            (_, "/freelance") => "en/freelance",
            _ => "en/jobs",
        };
        let more = if s["capped"] == true { "+" } else { "" };
        writeln!(out, "{} | {}{more} new | {}/{list}?{}", text("label"), s["total"], account::site(), text("query"))?;
        for job in s["jobs"].as_array().into_iter().flatten() {
            writeln!(out, "  {} | {} | {}", job["id"], job["title"].as_str().unwrap_or_default(), job["company"].as_str().unwrap_or("company not named"))?;
        }
    }
    if all.is_empty() && searches.is_empty() {
        writeln!(out, "\nNothing is tracked yet. Offer to look for jobs, ask what they search and for their CV.")?;
    }
    let good = all.iter().filter(|a: &&Value| a["status"] != "draft").count();
    write!(
        out,
        "\n{good} applications so far. Name at most three steps, the most useful first, each with its reason from this list, and ask which one to do. Read a new job with job_get before you recommend it. Closed or finished things are not worth a word."
    )?;
    Ok(out)
}
