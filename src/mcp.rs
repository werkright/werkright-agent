//! The agent's MCP server on stdio. Stdout carries the protocol, so nothing else may print there.

use crate::flows::{self, Target};
use crate::{account, daily, doctor, guide, jobs, plan, report};
use anyhow::Result;
use reqwest::Method;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::{Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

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
    /// draft (prepared, nothing sent), received, applied, in_contact, interviewing, offer, accepted, rejected, withdrawn or archived. Usually left out:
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
    /// draft, received, applied, message_in, message_out, interview, offer, accepted, rejected, withdrawn or note.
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
fn ready(mut files: BTreeMap<String, String>) -> Result<BTreeMap<String, String>, String> {
    if let Some(path) = files.values().flat_map(|paths| paths.lines()).find(|p| !std::path::Path::new(p).is_file()) {
        return Err(format!("no such file: {path}"));
    }
    if cfg!(windows) {
        // Flows read the file name after the last slash, Windows takes either kind.
        files.values_mut().for_each(|path| *path = path.replace('\\', "/"));
    }
    Ok(files)
}

fn text(result: Result<Value>) -> Result<String, String> {
    result.and_then(|v| Ok(serde_json::to_string_pretty(&v)?)).map_err(|e| e.to_string())
}

#[tool_router]
impl Agent {
    #[tool(name = "status", description = "Agent and engine versions, and whether a browser and the werkright account are set up on this machine", annotations(read_only_hint = true))]
    fn status(&self) -> Json<doctor::Report> {
        Json(doctor::diagnose())
    }

    #[tool(
        name = "guide",
        description = "How to work on this well. Call it before you match jobs to the user (`matching`), improve or adapt a CV (`cv`) write a cover letter (`letter`), or do, discuss or set up the daily run (`daily`)",
        annotations(read_only_hint = true)
    )]
    fn guide(&self, params: Parameters<guide::About>) -> String {
        guide::text(params.0.topic).into()
    }

    #[tool(
        name = "daily_start",
        description = "Begins the daily run: the user's wishes, what waits for them, follow ups due and the applications to look for in their mail. Read guide `daily` first. With review it shows the last report instead, to go through it with the user"
    )]
    async fn daily_start(&self, params: Parameters<daily::Start>) -> Result<String, String> {
        daily::start(params.0).await.map_err(|e| e.to_string())
    }

    #[tool(name = "daily_done", description = "Ends the daily run with its report, always, also when nothing was found. Only then the jobs shown count as seen")]
    fn daily_done(&self, params: Parameters<daily::Done>) -> Result<String, String> {
        daily::done(params.0).map_err(|e| e.to_string())
    }

    #[tool(name = "daily_decide", description = "What the user said about steps found in their mail: confirmed ones go into the tracker, wrong ones are dropped. Only after the user answered")]
    async fn daily_decide(&self, params: Parameters<daily::Decision>) -> Result<String, String> {
        daily::decide(params.0).await.map_err(|e| e.to_string())
    }

    #[tool(name = "daily_profile", description = "Saves what the user wants from the daily run, on this machine only. Show them the text first")]
    fn daily_profile(&self, params: Parameters<daily::Profile>) -> Result<String, String> {
        daily::save_profile(params.0).map_err(|e| e.to_string())
    }

    #[tool(
        name = "job_search",
        description = "Searches open jobs and freelance projects in Germany, Austria, Switzerland and the UK, all professions, one line per job. Turn what the user says in their own words into job titles and filters. Send only those, never text from the CV, a name or contact details",
        annotations(read_only_hint = true)
    )]
    async fn job_search(&self, params: Parameters<jobs::Search>) -> Result<String, String> {
        jobs::search(params.0).await.map_err(|e| e.to_string())
    }

    #[tool(name = "job_get", description = "The full ads of up to five jobs, with their facts, page and address. Read an ad before you say how well it fits", annotations(read_only_hint = true))]
    async fn job_get(&self, params: Parameters<jobs::Ads>) -> Result<String, String> {
        jobs::ads(params.0).await.map_err(|e| e.to_string())
    }

    #[tool(name = "document_pdf", description = "Turns an HTML file on this machine into a PDF with the installed browser, for a CV or a letter. Nothing leaves the machine")]
    async fn document_pdf(&self, params: Parameters<guide::Document>) -> Result<String, String> {
        guide::pdf(params.0).await.map_err(|e| e.to_string())
    }

    #[tool(name = "job_questions", description = "What a job's application form asks: one record per field with its id, label, kind, options and whether it is required. Sends nothing", annotations(read_only_hint = true))]
    async fn job_questions(&self, params: Parameters<JobUrl>) -> Result<String, String> {
        text(flows::run("questions", Target::of(&params.0.job), json!({ "job_url": null }), false).await)
    }

    #[tool(
        name = "job_apply",
        description = "Fills a job's application form in the werkright browser and opens a page where the user sees every value and approves or declines. Only their approval sends it. Waits up to 15 minutes for them"
    )]
    async fn job_apply(&self, params: Parameters<Apply>) -> Result<String, String> {
        let Apply { job, answers, files, dry_run } = params.0;
        let files = ready(files)?;
        if !dry_run {
            plan::admit_apply().await.map_err(|e| e.to_string())?;
        }
        let sent = flows::run("apply", Target::of(&job), json!({ "job_url": null, "answers": answers, "files": files }), dry_run).await;
        if !dry_run && sent.is_ok() {
            plan::count_apply().await;
        }
        text(sent)
    }

    #[tool(
        name = "plan_status",
        description = "The user's werkright plan: free or Pro, until when it is paid, whether it is cancelled, and what the free plan still allows today",
        annotations(read_only_hint = true)
    )]
    async fn plan_status(&self) -> Result<String, String> {
        text(plan::status().await)
    }

    #[tool(
        name = "plan_subscribe",
        description = "Prepares werkright Pro and returns the address of its payment page. Only when the user asks for it. It buys nothing: the user opens the page and pays there themselves"
    )]
    async fn plan_subscribe(&self) -> Result<String, String> {
        text(plan::subscribe().await)
    }

    #[tool(
        name = "plan_cancel",
        description = "Cancels werkright Pro to the end of the paid month. Only after the user clearly said so in this chat. They can take it back in their settings until then"
    )]
    async fn plan_cancel(&self) -> Result<String, String> {
        text(plan::cancel().await)
    }

    #[tool(
        name = "report_problem",
        description = "Offers the user to report the last failed run of a form to werkright. A page opens with the exact text, made on this machine without their answers and files, and only their button sends it. Use it when a form does not work, not for a missing or refused answer, and ask the user first"
    )]
    async fn report_problem(&self) -> Result<String, String> {
        text(report::offer().await)
    }

    #[tool(name = "site_signed_in", description = "Whether the user is signed in to a job site in the werkright browser", annotations(read_only_hint = true))]
    async fn site_signed_in(&self, params: Parameters<SiteUrl>) -> Result<String, String> {
        text(flows::run("signed_in", Target::of(&params.0.url), json!({ "job_url": null }), false).await)
    }

    #[tool(name = "site_sign_in", description = "Opens a job site in the werkright browser so the user signs in there by hand. Never ask for their password. Waits up to 10 minutes")]
    async fn site_sign_in(&self, params: Parameters<SiteUrl>) -> Result<String, String> {
        text(flows::run("sign_in", Target::of(&params.0.url), json!({ "job_url": null }), false).await)
    }

    #[tool(
        name = "site_profile",
        description = "The user's own profile on a job site: one record per field with its id, label, kind, options and present value. Changes nothing. They have to be signed in there",
        annotations(read_only_hint = true)
    )]
    async fn site_profile(&self, params: Parameters<SiteUrl>) -> Result<String, String> {
        text(flows::run("profile", Target::of(&params.0.url), json!({ "job_url": null }), false).await)
    }

    #[tool(
        name = "site_update_profile",
        description = "Changes the named fields of the user's profile on a job site, ids from `site_profile`, all others stay. An empty value clears a field. The user sees old and new value and approves or declines. Waits up to 15 minutes for them"
    )]
    async fn site_update_profile(&self, params: Parameters<SiteForm>) -> Result<String, String> {
        let SiteForm { url, values, files, dry_run } = params.0;
        text(flows::run("update_profile", Target::of(&url), json!({ "job_url": null, "changes": values, "files": ready(files)? }), dry_run).await)
    }

    #[tool(name = "site_sign_up_questions", description = "What a job site asks to create an account: one record per field. Sends nothing. Only when the user has no account there", annotations(read_only_hint = true))]
    async fn site_sign_up_questions(&self, params: Parameters<SiteUrl>) -> Result<String, String> {
        text(flows::run("sign_up_questions", Target::of(&params.0.url), json!({ "job_url": null }), false).await)
    }

    #[tool(
        name = "site_sign_up",
        description = "Prepares a new account for the user on a job site, ids from `site_sign_up_questions`. After their approval the form is filled, then the user types a password, accepts the terms and presses the register button by hand. Never ask for or suggest a password. Waits up to 15 minutes for each of the two steps"
    )]
    async fn site_sign_up(&self, params: Parameters<SiteForm>) -> Result<String, String> {
        let SiteForm { url, values, files, dry_run } = params.0;
        text(flows::run("sign_up", Target::of(&url), json!({ "job_url": null, "answers": values, "files": ready(files)? }), dry_run).await)
    }

    #[tool(name = "applications_list", description = "The user's tracked applications and enquiries, one line each, the one with the newest step first. application_get shows one with all its steps", annotations(read_only_hint = true))]
    async fn applications_list(&self) -> Result<String, String> {
        daily::list().await.map_err(|e| e.to_string())
    }

    #[tool(name = "application_get", description = "One application with all its steps, oldest first", annotations(read_only_hint = true))]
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

const INSTRUCTIONS: &str = "werkright finds jobs, helps with CVs and letters, applies and keeps track. Before you match jobs, change a CV or write a letter \
call guide and follow it. Find jobs with job_search and read them with job_get, it leaves out jobs the user tracks already. The user's CV stays with you: never put its text, a name or contact details \
into a search. Never invent a fact about the user. \
werkright runs site flows in the user's own browser and keeps the user's application tracker on werkright.com, \
which the user sees on the Applications page. Nothing is ever sent to a site without the user approving the exact text first. \
To apply: read the form with job_questions, prepare the answers with the user and never invent one, then job_apply. The user approves on \
a page that opens in their browser. After it was sent, save it with application_save, or add the step applied when it is tracked as a draft already. An application prepared but not sent is saved with the status draft. When a form does not work, ask the user whether to report it and call report_problem. Apply to one job at a time and only to jobs the user chose. \
A site that needs an account, for an employer's own accounts give the job's number: site_signed_in, then site_sign_in, or site_sign_up only when the user wants a new account there. \
To keep a profile current: site_profile, agree the changes with the user, then site_update_profile with only those. \
To track progress from mail: list the applications, search the user's mailbox for mail from each company or site, and add one step per \
relevant mail with its Message-ID (message_in for a reply, interview for an invitation, offer, rejected, received for a new enquiry). \
Write a short neutral summary as the step text, never copy the mail. A mail that matches no application and is a real enquiry or \
application confirmation becomes a new application via application_save. The tools need `werkright login` once.";

pub async fn serve() -> Result<()> {
    eprintln!("werkright agent {} serving MCP on stdio", env!("CARGO_PKG_VERSION"));
    if !account::signed_in() {
        eprintln!("not signed in to werkright.com, the tools need `werkright login`");
    }
    Agent.serve(rmcp::transport::stdio()).await?.waiting().await?;
    Ok(())
}
