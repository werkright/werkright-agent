//! The user's application tracker on werkright.com.

use crate::account;
use anyhow::{Result, bail};
use chrono::NaiveDate;
use reqwest::Method;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt::Write;

#[derive(Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// The user applied.
    Outbound,
    /// An employer or recruiter approached them.
    Inbound,
}

#[derive(Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Prepared, nothing sent.
    Draft,
    Received,
    Applied,
    InContact,
    Interviewing,
    Offer,
    Accepted,
    Rejected,
    Withdrawn,
    Archived,
}

#[derive(Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Draft,
    Received,
    Applied,
    MessageIn,
    MessageOut,
    Interview,
    Offer,
    Accepted,
    Rejected,
    Withdrawn,
    Note,
}

/// An application as the tracker keeps it. Left out fields keep their value on an update.
#[derive(Deserialize, Serialize, JsonSchema)]
pub struct ApplicationInput {
    /// This agent's own id of the application (for example the folder name in the user's records). The same id
    /// updates the same application, so a sync can run again without duplicates.
    pub external_ref: Option<String>,
    /// A werkright job id when the job is listed on werkright.
    pub job_id: Option<i64>,
    pub direction: Option<Direction>,
    /// Usually left out, the newest event sets it.
    pub status: Option<Stage>,
    pub title: Option<String>,
    pub company: Option<String>,
    pub url: Option<String>,
    /// Where the job was found, a site's host name.
    pub source: Option<String>,
    pub location: Option<String>,
    pub contract: Option<String>,
    pub pay_text: Option<String>,
    /// YYYY-MM-DD.
    pub applied_at: Option<String>,
    /// YYYY-MM-DD, when the user should follow up.
    pub follow_up: Option<String>,
    pub note: Option<String>,
}

/// One step of an application.
#[derive(Deserialize, JsonSchema)]
pub struct EventInput {
    /// RFC 3339 time with offset, for a mail its Date header.
    pub at: String,
    pub kind: Kind,
    /// One or two plain sentences on what happened, no mail quotes and no personal data beyond what the user needs.
    #[serde(default)]
    pub text: String,
    /// The mail's Message-ID header when the step comes from a mail. It is hashed on this machine and only the hash
    /// is sent, so the same mail never adds the same step twice.
    pub message_id: Option<String>,
    /// This agent's own id of the step when it does not come from a mail.
    pub external_ref: Option<String>,
}

impl EventInput {
    fn body(self) -> Value {
        let external_ref = self.message_id.as_deref().map(account::mail_ref).or(self.external_ref);
        json!({ "at": self.at, "kind": self.kind, "text": self.text, "external_ref": external_ref })
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct Id {
    /// The application's id in the tracker.
    pub id: i64,
}

#[derive(Deserialize, JsonSchema)]
pub struct AddEvents {
    pub id: i64,
    pub events: Vec<EventInput>,
}

#[derive(Deserialize, JsonSchema)]
pub struct SyncItem {
    #[serde(flatten)]
    pub application: ApplicationInput,
    #[serde(default)]
    pub events: Vec<EventInput>,
}

#[derive(Deserialize, JsonSchema)]
pub struct Sync {
    /// At most 500 per call, each with an `external_ref`.
    pub items: Vec<SyncItem>,
}

pub fn kinds(a: &Value) -> impl Iterator<Item = (&str, &Value)> {
    a["timeline"].as_array().into_iter().flatten().map(|e| (e["kind"].as_str().unwrap_or_default(), e))
}

pub fn day(time: &str) -> Option<NaiveDate> {
    time.get(..10)?.parse().ok()
}

/// One application in a line: id, title, company, where, contract.
pub fn named(a: &Value) -> String {
    let text = |key: &str| a[key].as_str().unwrap_or_default();
    let place = [text("source"), text("contract")].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ");
    format!("{} | {} | {} | {place}", a["id"], text("title"), a["company"].as_str().unwrap_or("company not named")).replace('\n', " ")
}

pub async fn tracked() -> Result<Vec<Value>> {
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

pub async fn get(id: i64) -> Result<Value> {
    account::call(Method::GET, &format!("/applications/{id}"), None).await
}

pub async fn save(application: ApplicationInput) -> Result<Value> {
    account::call(Method::POST, "/applications", Some(serde_json::to_value(application)?)).await
}

pub async fn add(steps: AddEvents) -> Result<Value> {
    let events = steps.events.into_iter().map(EventInput::body).collect();
    account::call(Method::POST, &format!("/applications/{}/events", steps.id), Some(events)).await
}

pub async fn sync(all: Sync) -> Result<Value> {
    let mut items = Vec::with_capacity(all.items.len());
    for item in all.items {
        let mut body = serde_json::to_value(item.application)?;
        body["events"] = item.events.into_iter().map(EventInput::body).collect();
        items.push(body);
    }
    account::call(Method::POST, "/applications/sync", Some(Value::Array(items))).await
}
