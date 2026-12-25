//! The agent's MCP server on stdio. Stdout carries the protocol, so nothing else may print there.

use crate::account;
use crate::browser::flows;
use crate::tools::applications::{self, AddEvents, ApplicationInput, Id, Sync};
use crate::tools::forms::{Apply, JobUrl, SiteForm, SiteUrl, ready};
use crate::tools::{daily, guide, jobs, plan, report, status};
use anyhow::Result;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::{ContentBlock, Implementation, IntoContents, ServerCapabilities, ServerConfig};
use rmcp::{ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use serde_json::{Value, json};

#[derive(Clone)]
pub struct Agent;

type Answer = Result<String, Fault>;

/// What went wrong in words, the assistant reads it as the tool's answer.
pub struct Fault(String);

impl<E: Into<anyhow::Error>> From<E> for Fault {
    fn from(e: E) -> Self {
        Self(e.into().to_string())
    }
}

impl IntoContents for Fault {
    fn into_contents(self) -> Vec<ContentBlock> {
        self.0.into_contents()
    }
}

fn text(result: Result<Value>) -> Answer {
    Ok(serde_json::to_string_pretty(&result?)?)
}

#[tool_router]
impl Agent {
    #[tool(name = "status", description = "Agent and engine versions, and whether a browser and the werkright account are set up on this machine", annotations(read_only_hint = true))]
    fn status(&self) -> Json<status::Report> {
        Json(status::diagnose())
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
    async fn daily_start(&self, params: Parameters<daily::Start>) -> Answer {
        Ok(daily::start(params.0).await?)
    }

    #[tool(name = "daily_done", description = "Ends the daily run with its report, always, also when nothing was found. Only then the jobs shown count as seen")]
    fn daily_done(&self, params: Parameters<daily::Done>) -> Answer {
        Ok(daily::done(params.0)?)
    }

    #[tool(name = "daily_decide", description = "What the user said about steps found in their mail: confirmed ones go into the tracker, wrong ones are dropped. Only after the user answered")]
    async fn daily_decide(&self, params: Parameters<daily::Decision>) -> Answer {
        Ok(daily::decide(params.0).await?)
    }

    #[tool(name = "daily_profile", description = "Saves what the user wants from the daily run, on this machine only. Show them the text first")]
    fn daily_profile(&self, params: Parameters<daily::Profile>) -> Answer {
        Ok(daily::save_profile(params.0)?)
    }

    #[tool(
        name = "job_search",
        description = "Searches open jobs and freelance projects in Germany, Austria, Switzerland and the UK, all professions, one line per job. Turn what the user says in their own words into job titles and filters. Send only those, never text from the CV, a name or contact details",
        annotations(read_only_hint = true)
    )]
    async fn job_search(&self, params: Parameters<jobs::Search>) -> Answer {
        Ok(jobs::search(params.0).await?)
    }

    #[tool(name = "job_get", description = "The full ads of up to five jobs, with their facts, page and address. Read an ad before you say how well it fits", annotations(read_only_hint = true))]
    async fn job_get(&self, params: Parameters<jobs::Ads>) -> Answer {
        Ok(jobs::ads(params.0).await?)
    }

    #[tool(name = "document_pdf", description = "Turns an HTML file on this machine into a PDF with the installed browser, for a CV or a letter. Nothing leaves the machine")]
    async fn document_pdf(&self, params: Parameters<guide::Document>) -> Answer {
        Ok(guide::pdf(params.0).await?)
    }

    #[tool(name = "job_questions", description = "What a job's application form asks: one record per field with its id, label, kind, options and whether it is required. Sends nothing", annotations(read_only_hint = true))]
    async fn job_questions(&self, params: Parameters<JobUrl>) -> Answer {
        text(flows::run("questions", &params.0.job, json!({}), false).await)
    }

    #[tool(
        name = "job_apply",
        description = "Fills a job's application form in the werkright browser and opens a page where the user sees every value and approves or declines. Only their approval sends it. Waits up to 15 minutes for them"
    )]
    async fn job_apply(&self, params: Parameters<Apply>) -> Answer {
        let Apply { job, answers, files, dry_run } = params.0;
        let files = ready(files)?;
        if !dry_run {
            plan::admit_apply().await?;
        }
        let sent = flows::run("apply", &job, json!({ "answers": answers, "files": files }), dry_run).await;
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
    async fn plan_status(&self) -> Answer {
        text(plan::status().await)
    }

    #[tool(
        name = "plan_subscribe",
        description = "Prepares werkright Pro and returns the address of its payment page. Only when the user asks for it. It buys nothing: the user opens the page and pays there themselves"
    )]
    async fn plan_subscribe(&self) -> Answer {
        text(plan::subscribe().await)
    }

    #[tool(
        name = "plan_cancel",
        description = "Cancels werkright Pro to the end of the paid month. Only after the user clearly said so in this chat. They can take it back in their settings until then"
    )]
    async fn plan_cancel(&self) -> Answer {
        text(plan::cancel().await)
    }

    #[tool(
        name = "report_problem",
        description = "Offers the user to report the last failed run of a form to werkright. A page opens with the exact text, made on this machine without their answers and files, and only their button sends it. Use it when a form does not work, not for a missing or refused answer, and ask the user first"
    )]
    async fn report_problem(&self) -> Answer {
        text(report::offer().await)
    }

    #[tool(name = "site_signed_in", description = "Whether the user is signed in to a job site in the werkright browser", annotations(read_only_hint = true))]
    async fn site_signed_in(&self, params: Parameters<SiteUrl>) -> Answer {
        text(flows::run("signed_in", &params.0.url, json!({}), false).await)
    }

    #[tool(name = "site_sign_in", description = "Opens a job site in the werkright browser so the user signs in there by hand. Never ask for their password. Waits up to 10 minutes")]
    async fn site_sign_in(&self, params: Parameters<SiteUrl>) -> Answer {
        text(flows::run("sign_in", &params.0.url, json!({}), false).await)
    }

    #[tool(
        name = "site_profile",
        description = "The user's own profile on a job site: one record per field with its id, label, kind, options and present value. Changes nothing. They have to be signed in there",
        annotations(read_only_hint = true)
    )]
    async fn site_profile(&self, params: Parameters<SiteUrl>) -> Answer {
        text(flows::run("profile", &params.0.url, json!({}), false).await)
    }

    #[tool(
        name = "site_update_profile",
        description = "Changes the named fields of the user's profile on a job site, ids from `site_profile`, all others stay. An empty value clears a field. The user sees old and new value and approves or declines. Waits up to 15 minutes for them"
    )]
    async fn site_update_profile(&self, params: Parameters<SiteForm>) -> Answer {
        let SiteForm { url, values, files, dry_run } = params.0;
        text(flows::run("update_profile", &url, json!({ "changes": values, "files": ready(files)? }), dry_run).await)
    }

    #[tool(name = "site_sign_up_questions", description = "What a job site asks to create an account: one record per field. Sends nothing. Only when the user has no account there", annotations(read_only_hint = true))]
    async fn site_sign_up_questions(&self, params: Parameters<SiteUrl>) -> Answer {
        text(flows::run("sign_up_questions", &params.0.url, json!({}), false).await)
    }

    #[tool(
        name = "site_sign_up",
        description = "Prepares a new account for the user on a job site, ids from `site_sign_up_questions`. After their approval the form is filled, then the user types a password, accepts the terms and presses the register button by hand. Never ask for or suggest a password. Waits up to 15 minutes for each of the two steps"
    )]
    async fn site_sign_up(&self, params: Parameters<SiteForm>) -> Answer {
        let SiteForm { url, values, files, dry_run } = params.0;
        text(flows::run("sign_up", &url, json!({ "answers": values, "files": ready(files)? }), dry_run).await)
    }

    #[tool(name = "applications_list", description = "The user's tracked applications and enquiries, one line each, the one with the newest step first. application_get shows one with all its steps", annotations(read_only_hint = true))]
    async fn applications_list(&self) -> Answer {
        Ok(applications::list().await?)
    }

    #[tool(name = "application_get", description = "One application with all its steps, oldest first", annotations(read_only_hint = true))]
    async fn application_get(&self, params: Parameters<Id>) -> Answer {
        text(applications::get(params.0.id).await)
    }

    #[tool(
        name = "application_save",
        description = "Creates an application, or updates the one with the same external_ref or job_id. Returns it with its steps"
    )]
    async fn application_save(&self, params: Parameters<ApplicationInput>) -> Answer {
        text(applications::save(params.0).await)
    }

    #[tool(
        name = "application_add_events",
        description = "Adds steps to an application, a step already there (same mail or external_ref) is skipped. The application moves to the stage of its newest step"
    )]
    async fn application_add_events(&self, params: Parameters<AddEvents>) -> Answer {
        text(applications::add(params.0).await)
    }

    #[tool(
        name = "applications_sync",
        description = "Saves many applications with their steps at once, all or nothing, matched by external_ref. Running it again changes nothing that is already there"
    )]
    async fn applications_sync(&self, params: Parameters<Sync>) -> Answer {
        text(applications::sync(params.0).await)
    }
}

#[tool_handler]
impl ServerHandler for Agent {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("werkright", env!("CARGO_PKG_VERSION")))
            .with_instructions(include_str!("../guide/instructions.md").trim_end())
    }
}

pub async fn serve() -> Result<()> {
    eprintln!("werkright agent {} serving MCP on stdio", env!("CARGO_PKG_VERSION"));
    if !account::signed_in() {
        eprintln!("not signed in to werkright.com, the tools need `werkright login`");
    }
    Agent.serve(rmcp::transport::stdio()).await?.waiting().await?;
    Ok(())
}
