//! What the assistant hands over to read, fill and send a site's form.

use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;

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

/// The files as flows take them, or the one that is not there.
pub fn ready(mut files: BTreeMap<String, String>) -> Result<BTreeMap<String, String>> {
    if let Some(path) = files.values().flat_map(|paths| paths.lines()).find(|p| !std::path::Path::new(p).is_file()) {
        bail!("no such file: {path}");
    }
    if cfg!(windows) {
        // Flows read the file name after the last slash, Windows takes either kind.
        files.values_mut().for_each(|path| *path = path.replace('\\', "/"));
    }
    Ok(files)
}
