//! The agent's MCP server on stdio. Stdout carries the protocol, so nothing else may print there.

use crate::account;
use crate::browser::page::Page;
use crate::browser::runs;
use crate::texts::texts;
use crate::tools::applications::{self, AddEvents, ApplicationInput, Id, Sync};
use crate::tools::forms::{self, Apply, JobUrl, SiteForm, SiteUrl};
use crate::tools::{daily, guide, jobs, plan, report, status, suggest};
use crate::update;
use anyhow::{Result, bail};
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::{ContentBlock, Implementation, IntoContents, MetaObject, ServerCapabilities, ServerConfig};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use serde_json::Value;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, ReadBuf, Stdin};

#[derive(Clone)]
pub struct Agent;

type Answer = Result<String, Fault>;
type Call = RequestContext<RoleServer>;

/// What went wrong in words, the assistant reads it as the tool's answer.
pub struct Fault(String);

impl<E: Into<anyhow::Error>> From<E> for Fault {
    fn from(e: E) -> Self {
        Self(format!("{:#}", e.into()))
    }
}

impl IntoContents for Fault {
    fn into_contents(self) -> Vec<ContentBlock> {
        self.0.into_contents()
    }
}

/// Claude Code then asks the person even when they allowed every tool.
fn asks_first() -> MetaObject {
    let mut meta = MetaObject::new();
    meta.insert("anthropic/requiresUserInteraction".into(), true.into());
    meta
}

fn text(result: Result<Value>) -> Answer {
    Ok(serde_json::to_string_pretty(&result?)?)
}

#[tool_router]
impl Agent {
    #[tool(name = "status", description = "Agent and engine versions, and whether a browser and the werkright account are set up on this machine", annotations(read_only_hint = true))]
    async fn status(&self) -> Json<status::Report> {
        Json(status::diagnose().await)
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
        name = "account_sign_in",
        description = "Connects this agent to the user's werkright account. Opens werkright.com in their browser, where they sign in or register and approve it themselves. Call it when a tool says they are not signed in. Go on with run_result while it waits for them",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn account_sign_in(&self, call: Call) -> Answer {
        let job = |page: Arc<Page>| async move {
            tokio::select! {
                done = account::login(false) => done.map(|()| "signed in".into()),
                () = page.stopping() => bail!("the sign in was stopped"),
            }
        };
        Ok(runs::start("account_sign_in", texts().agent_title.into(), call.ct.cancelled(), job).await?)
    }

    #[tool(
        name = "daily_start",
        description = "Begins the daily run: the user's wishes, what waits for them, follow ups due and the applications to look for in their mail. Read guide `daily` first. With review it shows the last report instead, to go through it with the user",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn daily_start(&self, params: Parameters<daily::Start>) -> Answer {
        Ok(daily::start(params.0).await?)
    }

    #[tool(name = "daily_done", description = "Ends the daily run with its report, always, also when nothing was found. Only then the jobs shown count as seen", annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false))]
    fn daily_done(&self, params: Parameters<daily::Done>) -> Answer {
        Ok(daily::done(params.0)?)
    }

    #[tool(name = "daily_decide", description = "What the user said about steps found in their mail: confirmed ones go into the tracker, wrong ones are dropped. Only after the user answered", annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false))]
    async fn daily_decide(&self, params: Parameters<daily::Decision>) -> Answer {
        Ok(daily::decide(params.0).await?)
    }

    #[tool(name = "daily_profile", description = "Saves what the user wants from the daily run, on this machine only. Show them the text first", annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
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

    #[tool(name = "document_pdf", description = "Turns an HTML file on this machine into a PDF with the installed browser, for a CV or a letter. Nothing leaves the machine", annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false))]
    async fn document_pdf(&self, params: Parameters<guide::Document>) -> Answer {
        Ok(guide::pdf(params.0).await?)
    }

    #[tool(name = "job_questions", description = "What a job's application form asks: one record per field with its id, label, kind, options and whether it is required. Sends nothing", annotations(read_only_hint = true))]
    async fn job_questions(&self, params: Parameters<JobUrl>, call: Call) -> Answer {
        Ok(forms::read("job_questions", "questions", params.0.job, call.ct.cancelled()).await?)
    }

    #[tool(
        name = "job_apply",
        description = "Fills a job's application form in the werkright browser and opens a page where the user sees every value and approves or declines. Only their approval sends it. Answers after 45 seconds at the latest, when it still waits for the user go on with run_result",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = false, open_world_hint = true)
    )]
    async fn job_apply(&self, params: Parameters<Apply>, call: Call) -> Answer {
        Ok(forms::apply(params.0, call.ct.cancelled()).await?)
    }

    #[tool(
        name = "run_result",
        description = "The result of the last account_sign_in, job_apply, site or report tool that was still going on, or that it still is. Waits up to 45 seconds. Call it again until the run ends, an application was sent only when it says so",
        annotations(read_only_hint = true)
    )]
    async fn run_result(&self, call: Call) -> Answer {
        Ok(runs::result(call.ct.cancelled()).await?)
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
        description = "Prepares werkright Pro and returns the address of its payment page. Only when the user asks for it. It buys nothing: the user opens the page and pays there themselves",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn plan_subscribe(&self) -> Answer {
        text(plan::subscribe().await)
    }

    #[tool(
        name = "plan_cancel",
        description = "Cancels werkright Pro to the end of the paid month. Only after the user clearly said so in this chat. They can take it back in their settings until then",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = true, open_world_hint = false),
        meta = asks_first()
    )]
    async fn plan_cancel(&self) -> Answer {
        text(plan::cancel().await)
    }

    #[tool(
        name = "report_problem",
        description = "Offers the user to report the last failed run of a form to werkright. A page opens with the exact text, made on this machine without their answers and files, and only their button sends it. Use it when a form does not work, not for a missing or refused answer, and ask the user first",
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = true)
    )]
    async fn report_problem(&self, call: Call) -> Answer {
        Ok(report::offer(call.ct.cancelled()).await?)
    }

    #[tool(
        name = "suggest_improvement",
        description = "Offers the user to send werkright an idea: a filter or a feature they missed, an ad that was read wrong, an employer that is not listed, an answer of these tools you could not work with. A page opens with the exact text and only their button sends it. Ask first, at most once in a conversation and never in the middle of an application. For a form that failed use report_problem",
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn suggest_improvement(&self, params: Parameters<suggest::Suggestion>, call: Call) -> Answer {
        Ok(suggest::improvement(params.0, call.ct.cancelled()).await?)
    }

    #[tool(
        name = "next_steps",
        description = "What the user could do next: drafts to decide, follow ups due, steps found in mail, applications without an answer and saved searches with new jobs. Call it when they ask what to do, what is new or how it stands, or when they start without a task",
        annotations(read_only_hint = true)
    )]
    async fn next_steps(&self) -> Answer {
        Ok(suggest::next_steps().await?)
    }

    #[tool(name = "site_signed_in", description = "Whether the user is signed in to a job site in the werkright browser", annotations(read_only_hint = true))]
    async fn site_signed_in(&self, params: Parameters<SiteUrl>, call: Call) -> Answer {
        Ok(forms::read("site_signed_in", "signed_in", params.0.url, call.ct.cancelled()).await?)
    }

    #[tool(
        name = "site_sign_in",
        description = "Opens a job site in the werkright browser so the user signs in there by hand. Never ask for their password. Go on with run_result while it waits for them",
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = true)
    )]
    async fn site_sign_in(&self, params: Parameters<SiteUrl>, call: Call) -> Answer {
        Ok(forms::read("site_sign_in", "sign_in", params.0.url, call.ct.cancelled()).await?)
    }

    #[tool(
        name = "site_profile",
        description = "The user's own profile on a job site: one record per field with its id, label, kind, options and present value. Changes nothing. They have to be signed in there",
        annotations(read_only_hint = true)
    )]
    async fn site_profile(&self, params: Parameters<SiteUrl>, call: Call) -> Answer {
        Ok(forms::read("site_profile", "profile", params.0.url, call.ct.cancelled()).await?)
    }

    #[tool(
        name = "site_update_profile",
        description = "Changes the named fields of the user's profile on a job site, ids from `site_profile`, all others stay. An empty value clears a field. The user sees old and new value and approves or declines. Go on with run_result while it waits for them",
        annotations(read_only_hint = false, destructive_hint = true, open_world_hint = true)
    )]
    async fn site_update_profile(&self, params: Parameters<SiteForm>, call: Call) -> Answer {
        Ok(forms::send("site_update_profile", "update_profile", "changes", params.0, call.ct.cancelled()).await?)
    }

    #[tool(name = "site_sign_up_questions", description = "What a job site asks to create an account: one record per field. Sends nothing. Only when the user has no account there", annotations(read_only_hint = true))]
    async fn site_sign_up_questions(&self, params: Parameters<SiteUrl>, call: Call) -> Answer {
        Ok(forms::read("site_sign_up_questions", "sign_up_questions", params.0.url, call.ct.cancelled()).await?)
    }

    #[tool(
        name = "site_sign_up",
        description = "Prepares a new account for the user on a job site, ids from `site_sign_up_questions`. After their approval the form is filled, then the user types a password, accepts the terms and presses the register button by hand. Never ask for or suggest a password. Go on with run_result while it waits for them",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = false, open_world_hint = true)
    )]
    async fn site_sign_up(&self, params: Parameters<SiteForm>, call: Call) -> Answer {
        Ok(forms::send("site_sign_up", "sign_up", "answers", params.0, call.ct.cancelled()).await?)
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
        description = "Creates an application, or updates the one with the same external_ref or job_id. Returns it with its steps",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn application_save(&self, params: Parameters<ApplicationInput>) -> Answer {
        text(applications::save(params.0).await)
    }

    #[tool(
        name = "application_add_events",
        description = "Adds steps to an application, a step already there (same mail or external_ref) is skipped. The application moves to the stage of its newest step",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn application_add_events(&self, params: Parameters<AddEvents>) -> Answer {
        text(applications::add(params.0).await)
    }

    #[tool(
        name = "applications_sync",
        description = "Saves many applications with their steps at once, all or nothing, matched by external_ref. Running it again changes nothing that is already there",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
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
    if !account::has_token() {
        eprintln!("not signed in to werkright.com, the tools need account_sign_in or `werkright login`");
    }
    tokio::spawn(update::look());
    let (stdin, stdout) = rmcp::transport::stdio();
    let service = Agent.serve((Input(stdin), stdout)).await?;
    tokio::select! {
        ended = service.waiting() => drop(ended?),
        () = quit() => {}
    }
    runs::close().await;
    Ok(())
}

/// Stdin that stops a run nobody approved the moment the assistant is gone, the protocol notices only seconds later.
struct Input(Stdin);

impl AsyncRead for Input {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let read = Pin::new(&mut self.0).poll_read(cx, buf);
        if matches!(read, Poll::Ready(_)) && buf.filled().len() == before {
            runs::stop();
        }
        read
    }
}

/// Assistants end us by closing stdin or with a signal.
async fn quit() {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}
