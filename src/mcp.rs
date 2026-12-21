//! The agent's MCP server on stdio. Stdout carries the protocol, so nothing else may print there.

use crate::{account, doctor};
use anyhow::Result;
use reqwest::Method;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::{Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone)]
pub struct Agent;

/// An application as the tracker keeps it. Left out fields keep their value on an update.
#[derive(Deserialize, Serialize, JsonSchema)]
pub struct ApplicationInput {
    /// This agent's own id of the application (for example the folder name in the user's records). The same id
    /// updates the same application, so a sync can run again without duplicates.
    pub external_ref: Option<String>,
    /// A werkright job id when the job is listed on werkright.
    pub job_id: Option<i64>,
    /// `outbound` when the user applied, `inbound` when an employer or recruiter approached them.
    pub direction: Option<String>,
    /// received, applied, in_contact, interviewing, offer, accepted, rejected, withdrawn or archived. Usually left out:
    /// the newest event sets it.
    pub status: Option<String>,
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
    /// received, applied, message_in, message_out, interview, offer, accepted, rejected, withdrawn or note.
    pub kind: String,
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
        serde_json::json!({ "at": self.at, "kind": self.kind, "text": self.text, "external_ref": external_ref })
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

fn text(result: Result<Value>) -> Result<String, String> {
    result.and_then(|v| Ok(serde_json::to_string_pretty(&v)?)).map_err(|e| e.to_string())
}

#[tool_router]
impl Agent {
    #[tool(name = "status", description = "Agent and engine versions, and whether Chrome and the browser extension bridge are set up on this machine")]
    fn status(&self) -> Json<doctor::Report> {
        Json(doctor::diagnose())
    }

    #[tool(name = "applications_list", description = "The user's tracked applications and enquiries, the most recently changed first, each with its stage and newest step")]
    async fn applications_list(&self) -> Result<String, String> {
        text(account::call(Method::GET, "/applications", None).await)
    }

    #[tool(name = "application_get", description = "One application with all its steps, oldest first")]
    async fn application_get(&self, params: Parameters<Id>) -> Result<String, String> {
        text(account::call(Method::GET, &format!("/applications/{}", params.0.id), None).await)
    }

    #[tool(
        name = "application_save",
        description = "Creates an application, or updates the one with the same external_ref or job_id. Returns it with its steps"
    )]
    async fn application_save(&self, params: Parameters<ApplicationInput>) -> Result<String, String> {
        let body = serde_json::to_value(params.0).map_err(|e| e.to_string())?;
        text(account::call(Method::POST, "/applications", Some(body)).await)
    }

    #[tool(
        name = "application_add_events",
        description = "Adds steps to an application, a step already there (same mail or external_ref) is skipped. The application moves to the stage of its newest step"
    )]
    async fn application_add_events(&self, params: Parameters<AddEvents>) -> Result<String, String> {
        let events: Vec<Value> = params.0.events.into_iter().map(EventInput::body).collect();
        text(account::call(Method::POST, &format!("/applications/{}/events", params.0.id), Some(Value::Array(events))).await)
    }

    #[tool(
        name = "applications_sync",
        description = "Saves many applications with their steps at once, all or nothing, matched by external_ref. Running it again changes nothing that is already there"
    )]
    async fn applications_sync(&self, params: Parameters<Sync>) -> Result<String, String> {
        let mut items = Vec::with_capacity(params.0.items.len());
        for item in params.0.items {
            let mut body = serde_json::to_value(item.application).map_err(|e| e.to_string())?;
            body["events"] = Value::Array(item.events.into_iter().map(EventInput::body).collect());
            items.push(body);
        }
        text(account::call(Method::POST, "/applications/sync", Some(Value::Array(items))).await)
    }
}

#[tool_handler]
impl ServerHandler for Agent {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("werkright", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

const INSTRUCTIONS: &str = "werkright runs site flows in the user's own browser and keeps the user's application tracker on werkright.com, \
which the user sees on the Applications page. Nothing is ever sent to a site without the user approving the exact text first. \
To track progress from mail: list the applications, search the user's mailbox for mail from each company or site, and add one step per \
relevant mail with its Message-ID (message_in for a reply, interview for an invitation, offer, rejected, received for a new enquiry). \
Write a short neutral summary as the step text, never copy the mail. A mail that matches no application and is a real enquiry or \
application confirmation becomes a new application via application_save. The tools need `werkright login` once.";

pub async fn serve() -> Result<()> {
    eprintln!("werkright agent {} serving MCP on stdio", env!("CARGO_PKG_VERSION"));
    if !account::signed_in() {
        eprintln!("not signed in to werkright.com, the tracker tools need `werkright login`");
    }
    Agent.serve(rmcp::transport::stdio()).await?.waiting().await?;
    Ok(())
}
