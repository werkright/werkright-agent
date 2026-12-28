//! The page on which the person answers: approve the exact values, or say that a step in the browser is done. One page
//! per run, it stays until the run is over and says how it ended. No tool answers it. A program that controls the
//! person's own browser or reads their processes could, the page cannot prevent that.

use crate::loopback::{Loopback, Request};
use crate::update;
use crate::texts::{locale, texts};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::sync::{Notify, OnceCell, oneshot};

/// A page that asked for news this recently is still open.
const STILL_OPEN: Duration = Duration::from_secs(5);
/// How long the page can be reloaded after the run.
const LINGER: Duration = Duration::from_secs(600);
const OPENER_WAIT: Duration = Duration::from_secs(3);

struct View {
    title: String,
    body: String,
    /// The buttons and who waits for them.
    ask: Option<(String, oneshot::Sender<bool>)>,
    over: bool,
    /// The browser got the page as it is at its end.
    shown: bool,
    /// When a browser last loaded the page.
    loaded: Option<Instant>,
}

pub struct Page {
    /// The runtime that outlives a run's own thread.
    home: Handle,
    view: Mutex<View>,
    address: OnceCell<String>,
    stopped: AtomicBool,
    stop: Notify,
    approved: AtomicBool,
    refused: AtomicBool,
    /// The page showed how the run ended.
    told: Notify,
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The values word for word, a screenshot below them.
pub fn values<'a>(fields: impl Iterator<Item = (&'a str, String)>, screenshot: Option<&str>) -> String {
    let rows: String = fields.map(|(k, v)| format!("<dt>{}</dt><dd>{}</dd>", escape(k), escape(&v))).collect();
    let shot = screenshot.map(|s| format!("<img alt=\"\" src=\"data:image/png;base64,{}\">", escape(s))).unwrap_or_default();
    format!("<dl>{rows}</dl>{shot}")
}

pub fn line(text: &str) -> String {
    format!("<p>{}</p>", escape(text))
}

pub fn strong(text: &str) -> String {
    format!("<p><b>{}</b></p>", escape(text))
}

impl Page {
    /// Has to be called on the program's main runtime.
    pub fn new(title: String) -> Arc<Self> {
        Arc::new(Self {
            home: Handle::current(),
            view: Mutex::new(View { title, body: line(texts().working), ask: None, over: false, shown: false, loaded: None }),
            address: OnceCell::new(),
            stopped: AtomicBool::new(false),
            stop: Notify::new(),
            approved: AtomicBool::new(false),
            refused: AtomicBool::new(false),
            told: Notify::new(),
        })
    }

    fn view(&self) -> MutexGuard<'_, View> {
        self.view.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the person still has the page open.
    pub fn open(&self) -> bool {
        self.view().loaded.is_some_and(|at| at.elapsed() < STILL_OPEN)
    }

    /// Whether the person is asked right now.
    pub fn asking(&self) -> bool {
        self.view().ask.is_some()
    }

    /// From then on something may leave this machine, and nothing but the run itself ends it.
    pub fn approve(&self) {
        self.approved.store(true, Ordering::SeqCst);
    }

    pub fn approved(&self) -> bool {
        self.approved.load(Ordering::SeqCst)
    }

    /// They cancelled or declined, which is no fault of the flow.
    pub fn refused(&self) -> bool {
        self.refused.load(Ordering::SeqCst)
    }

    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    /// Ends the run when nothing is approved yet.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.stop.notify_waiters();
    }

    /// Returns once the run has to end.
    pub async fn stopping(&self) {
        loop {
            let told = self.stop.notified();
            if self.stopped() && !self.approved() {
                return;
            }
            told.await;
        }
    }

    /// Shows `body` with the two buttons, returns whether the person pressed the first one.
    pub async fn ask(self: &Arc<Self>, title: String, body: String, yes: &str, no: &str, wait: Duration) -> Result<bool, String> {
        let (sender, answered) = oneshot::channel();
        // An answer counts only for the question it was given to.
        let key = secret()?;
        let buttons = format!("<form method=\"post\"><button formaction=\"?{key}=yes\">{}</button><button class=\"no\" formaction=\"?{key}=no\">{}</button></form>", escape(yes), escape(no));
        {
            let mut view = self.view();
            view.title = title;
            view.body = body + &buttons;
            view.ask = Some((key, sender));
            view.over = false;
        }
        let answer = async {
            self.show().await?;
            tokio::select! {
                answer = answered => answer.map_err(|_| "the page was closed".to_string()),
                () = self.stopping() => Err("stopped before the user answered".into()),
                () = tokio::time::sleep(wait) => Err(format!("no answer within {} minutes", wait.as_secs() / 60)),
            }
        }
        .await;
        self.work();
        self.refused.store(answer == Ok(false), Ordering::SeqCst);
        answer
    }

    fn work(&self) {
        let mut view = self.view();
        view.ask = None;
        view.body = line(texts().working);
    }

    /// The last thing the page says.
    pub fn end(&self, title: &str, body: String) {
        let mut view = self.view();
        view.title = title.into();
        view.body = body + &line(texts().close);
        view.ask = None;
        view.over = true;
        view.shown = false;
    }

    /// How the run ended, as `end` was told.
    pub fn ended(&self) -> (String, String) {
        let view = self.view();
        (view.title.clone(), view.body.strip_suffix(&line(texts().close)).unwrap_or(&view.body).into())
    }

    /// Waits a moment for an open page to load the end, before the program quits.
    pub async fn told(&self) {
        if self.open() {
            let shown = async {
                loop {
                    let told = self.told.notified();
                    if self.view().shown {
                        return;
                    }
                    told.await;
                }
            };
            let _ = tokio::time::timeout(STILL_OPEN, shown).await;
        }
    }

    /// Opens the page in the person's own browser, unless it is still open there.
    async fn show(self: &Arc<Self>) -> Result<(), String> {
        let address = self.address.get_or_try_init(|| self.serve()).await?;
        if self.open() {
            return Ok(());
        }
        open(address).await
    }

    /// Goes on in a tab the person has open already, instead of a new one.
    pub async fn take(self: &Arc<Self>, tab: Request) -> Result<(), String> {
        let address = self.address.get_or_try_init(|| self.serve()).await?;
        self.view().loaded = Some(Instant::now());
        tab.answer("303 See Other", &format!("location: {address}\r\n"), "").await;
        Ok(())
    }

    async fn serve(self: &Arc<Self>) -> Result<String, String> {
        let path = format!("/{}", secret()?);
        let page = self.clone();
        let serving = self.home.spawn(async move {
            let mut server = Loopback::open().await.map_err(|e| format!("{e:#}"))?;
            let address = format!("{}{path}", server.origin);
            tokio::spawn(async move {
                let mut last = None;
                loop {
                    let request = match last {
                        None => server.next().await,
                        Some(end) => tokio::time::timeout_at(end, server.next()).await.ok().flatten(),
                    };
                    let Some(request) = request else { return };
                    let (at, query) = request.path.split_once('?').unwrap_or((&request.path, ""));
                    if at != path {
                        request.answer("404 Not Found", "", "").await;
                    } else if request.method == "POST" {
                        page.press(query);
                        // Back to the page itself, a reload must not press again.
                        request.answer("303 See Other", &format!("location: {path}\r\n"), "").await;
                    } else {
                        let (html, over) = page.html();
                        request.answer("200 OK", "", &html).await;
                        if over {
                            page.view().shown = true;
                            page.told.notify_one();
                            last.get_or_insert(tokio::time::Instant::now() + LINGER);
                        } else {
                            last = None;
                        }
                    }
                }
            });
            Ok(address)
        });
        serving.await.map_err(|e| e.to_string())?
    }

    fn press(&self, query: &str) {
        let mut view = self.view();
        let pressed = view.ask.as_ref().and_then(|(key, _)| query.strip_prefix(key.as_str())?.strip_prefix('='));
        let yes = match pressed {
            Some("yes") => true,
            Some("no") => false,
            _ => return,
        };
        view.body = line(texts().working);
        if let Some((_, sender)) = view.ask.take() {
            let _ = sender.send(yes);
        }
    }

    fn html(&self) -> (String, bool) {
        let mut view = self.view();
        view.loaded = Some(Instant::now());
        // While the run works the page looks for news, a question stays as it is.
        let news = if view.ask.is_none() && !view.over { "<meta http-equiv=\"refresh\" content=\"2\">" } else { "" };
        let title = escape(&view.title);
        let newer = update::newer().map(|version| format!("<footer>werkright {version} {} <a href=\"{}\" target=\"_blank\">{}</a></footer>", texts().is_out, update::PAGE, texts().how_to_update));
        let html = format!(
            "<!doctype html><html lang=\"{}\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">{news}<title>{title}</title><style>{STYLE}</style><main><h1>{title}</h1>{}{}</main></html>",
            locale(),
            view.body,
            newer.unwrap_or_default()
        );
        (html, view.over)
    }
}

const STYLE: &str = include_str!("page.css");

/// Unguessable, in an address or as the name of a question.
pub fn secret() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("no randomness: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// Opens an address in the person's browser. An assistant may have started us without the desktop's settings, then the
/// system's opener finds nothing and the browser is started directly.
pub async fn open(address: &str) -> Result<(), String> {
    let address = address.to_string();
    let opened = tokio::task::spawn_blocking(move || {
        if open::that_detached_with_timeout(&address, OPENER_WAIT).is_ok() {
            return true;
        }
        let Some(browser) = super::installed() else { return false };
        let mut command = std::process::Command::new(browser);
        command.arg(&address).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let Ok(mut child) = command.spawn() else { return false };
        std::thread::sleep(OPENER_WAIT);
        // Still running, or handed over to the browser that was open already.
        child.try_wait().is_ok_and(|ended| ended.is_none_or(|status| status.success()))
    });
    if opened.await.unwrap_or(false) { Ok(()) } else { Err("no browser could be opened to ask the user. The agent has to run on their desktop, not over SSH or in a container".into()) }
}
