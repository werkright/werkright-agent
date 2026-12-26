//! What the person approved and how it ended, one file per run in the agent's folder on this machine. Written before
//! anything is sent, so a crash or a closed assistant leaves no doubt about it.

use crate::account;
use anyhow::{Context, Result};
use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Approved, the end is not known. After a crash this stays.
    Approved,
    /// The site confirmed it.
    Sent,
    /// Submitted, the site showed no confirmation.
    Submitted,
    NotSent,
    Unclear,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Attached {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Record {
    pub at: DateTime<Utc>,
    pub site: String,
    pub flow: String,
    /// The page the flow ran on.
    pub page: String,
    /// The job's number on werkright.
    #[serde(default)]
    pub job: Option<i64>,
    pub state: State,
    /// The site's confirmation, or why it failed.
    #[serde(default)]
    pub note: String,
    pub values: Value,
    #[serde(default)]
    pub files: Vec<Attached>,
}

fn folder() -> Result<PathBuf> {
    let folder = account::home()?.join("sent");
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

impl Record {
    /// The file only the user can read, replaced whole.
    pub fn save(&self) -> Result<()> {
        let folder = folder()?;
        let mut file = tempfile::NamedTempFile::new_in(&folder)?;
        serde_json::to_writer_pretty(&mut file, self)?;
        let site: String = self.site.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '-' }).collect();
        file.persist(folder.join(format!("{}-{site}.json", self.at.format("%Y-%m-%d-%H%M%S-%3f")))).context("the record of what is sent could not be written")?;
        Ok(())
    }

    pub fn told(&self) -> String {
        let how = match self.state {
            State::Sent => "and the site confirmed it",
            State::Submitted => "and submitted, the site showed no confirmation",
            State::Approved | State::Unclear => "but it is not clear whether it was sent, the mailbox may tell",
            State::NotSent => "but not sent",
        };
        format!("approved on {} {how}", self.at.with_timezone(&Local).format("%Y-%m-%d %H:%M"))
    }
}

/// The part of an address that names a page, without what campaigns add to it.
fn bare(page: &str) -> String {
    let Ok(mut url) = reqwest::Url::parse(page) else { return page.into() };
    let kept: Vec<(String, String)> = url.query_pairs().filter(|(k, _)| !k.starts_with("utm_") && k != "ref" && k != "source").map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    url.set_fragment(None);
    url.set_query(None);
    if !kept.is_empty() {
        url.query_pairs_mut().extend_pairs(kept);
    }
    url.as_str().trim_end_matches('/').into()
}

/// The newest application to this job that went out, or may have.
pub fn earlier(page: &str, job: Option<i64>) -> Result<Option<Record>> {
    let page = bare(page);
    let mut found: Option<Record> = None;
    for entry in std::fs::read_dir(folder()?)? {
        let path = entry?.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let record: Record = serde_json::from_slice(&std::fs::read(&path)?).with_context(|| format!("{} cannot be read, move it away to go on", path.display()))?;
        let same = record.flow == "apply" && (bare(&record.page) == page || (job.is_some() && record.job == job));
        if same && record.state != State::NotSent && found.as_ref().is_none_or(|f| f.at < record.at) {
            found = Some(record);
        }
    }
    Ok(found)
}
