//! Runs that take longer than an assistant waits for one tool call. A run goes on in the background, the call answers
//! after a while with "still going on" and the assistant asks again.

use super::page::Page;
use anyhow::{Result, bail};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::sync::watch;

/// Some assistants give up on a call after 60 seconds.
const PATIENCE: Duration = Duration::from_secs(45);
/// An approved run gets this long to end when the assistant is closed.
const LAST_WAIT: Duration = Duration::from_secs(300);

type Ended = Option<Result<String, String>>;

struct Run {
    tool: &'static str,
    page: Arc<Page>,
    ended: watch::Receiver<Ended>,
}

/// The newest run, its result stays until the next one starts.
static LAST: Mutex<Option<Arc<Run>>> = Mutex::new(None);

fn last() -> Option<Arc<Run>> {
    LAST.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Starts `job` and waits for it as long as an assistant may wait.
pub async fn start<F>(tool: &'static str, title: String, stopped: impl Future<Output = ()>, job: impl FnOnce(Arc<Page>) -> F) -> Result<String>
where
    F: Future<Output = Result<String>> + Send + 'static,
{
    let run = {
        let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(run) = last.as_ref().filter(|run| run.ended.borrow().is_none()) {
            bail!("{} is still going on, one run at a time. Call run_result for it first", run.tool);
        }
        let page = Page::new(title);
        let (sender, ended) = watch::channel(None);
        let job = job(page.clone());
        tokio::spawn(async move {
            // A panic must not leave the run open for ever.
            let result = match tokio::spawn(job).await {
                Ok(result) => result.map_err(|e| format!("{e:#}")),
                Err(e) => Err(format!("the run broke off: {e}")),
            };
            sender.send_replace(Some(result));
        });
        last.insert(Arc::new(Run { tool, page, ended })).clone()
    };
    wait(&run, stopped).await
}

/// The result of the newest run, or that it still goes on.
pub async fn result(stopped: impl Future<Output = ()>) -> Result<String> {
    match last() {
        Some(run) => wait(&run, stopped).await,
        None => bail!("no run since the agent started"),
    }
}

async fn wait(run: &Run, stopped: impl Future<Output = ()>) -> Result<String> {
    let mut ended = run.ended.clone();
    let over = async { ended.wait_for(Option::is_some).await.ok().and_then(|r| r.clone()) };
    tokio::select! {
        result = over => match result {
            Some(Ok(text)) => Ok(text),
            Some(Err(e)) => bail!(e),
            None => bail!("the run broke off"),
        },
        () = tokio::time::sleep(PATIENCE) => Ok(if run.page.asking() || run.tool == "account_sign_in" {
            format!("{} waits for the user, a page is open in their browser. Nothing is wrong. Tell them in one line, then call run_result until it ends. Do not start it again", run.tool)
        } else {
            format!("{} is still going on. Call run_result until it ends. Do not start it again", run.tool)
        }),
        () = stopped => {
            run.page.stop();
            bail!("the call was cancelled, a run that was not approved yet ends with it")
        }
    }
}

/// Ends a run nobody approved yet.
pub fn stop() {
    if let Some(run) = last() {
        run.page.stop();
    }
}

/// When the assistant is gone: a run nobody approved ends, an approved one finishes and is written down.
pub async fn close() {
    let Some(run) = last() else { return };
    run.page.stop();
    let mut ended = run.ended.clone();
    let _ = tokio::time::timeout(LAST_WAIT, ended.wait_for(Option::is_some)).await;
    run.page.told().await;
}
