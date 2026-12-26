//! Written help for the user's AI assistant, and the PDF of what it wrote.

use crate::browser;
use anyhow::{Context, Result, ensure};
use schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    /// Finding fitting jobs and saying how well they fit.
    Matching,
    /// Improving a CV or fitting it to a job.
    Cv,
    /// Writing a cover letter or a freelancer's message.
    Letter,
    /// The daily run on its own, going through its result with the user, and setting it up.
    Daily,
}

#[derive(Deserialize, JsonSchema)]
pub struct About {
    pub topic: Topic,
}

#[derive(Deserialize, JsonSchema)]
pub struct Document {
    /// Absolute path of the HTML file on this machine, with its styles inside.
    pub html: PathBuf,
    /// Absolute path of the PDF to write. A file that exists already is never overwritten.
    pub pdf: PathBuf,
}

pub fn text(topic: Topic) -> &'static str {
    match topic {
        Topic::Matching => include_str!("../../guide/matching.md"),
        Topic::Cv => include_str!("../../guide/cv.md"),
        Topic::Letter => include_str!("../../guide/letter.md"),
        Topic::Daily => include_str!("../../guide/daily.md"),
    }
}

/// Prints the page with the installed browser, in a profile that is gone afterwards.
pub async fn pdf(document: Document) -> Result<String> {
    let (html, pdf) = (document.html, document.pdf);
    ensure!(html.is_absolute() && pdf.is_absolute(), "both paths have to be absolute");
    ensure!(html.is_file(), "no such file: {}", html.display());
    ensure!(pdf.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")), "the file to write has to end in .pdf");
    ensure!(!pdf.exists(), "{} exists already, choose another name", pdf.display());
    let page = reqwest::Url::from_file_path(&html).ok().context("not a path a browser can open")?;
    let browser = browser::installed().context("no Chrome, Edge, Brave or Chromium found on this machine")?;
    let profile = tempfile::tempdir()?;
    let mut command = tokio::process::Command::new(browser);
    command
        .args(["--headless", "--disable-gpu", "--no-first-run", "--no-pdf-header-footer"])
        // The page may name addresses of others, nothing of the CV leaves the machine through them.
        .args(["--proxy-server=http://127.0.0.1:9", "--proxy-bypass-list=<-loopback>", "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"])
        .arg(format!("--user-data-dir={}", profile.path().display()))
        .arg(format!("--print-to-pdf={}", pdf.display()))
        .arg(page.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    tokio::time::timeout(Duration::from_secs(60), command.status()).await.context("the browser did not finish within a minute")??;
    let size = std::fs::metadata(&pdf).map(|m| m.len()).unwrap_or(0);
    ensure!(size > 0, "the browser wrote no PDF");
    Ok(format!("{} written, {} KB. Look at it before the user gets it", pdf.display(), size.div_ceil(1024)))
}
