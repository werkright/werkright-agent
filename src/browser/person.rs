//! The person a flow pauses for, asked on the run's page.

use super::page::{self, Page};
use super::record::{Record, State};
use crate::account::Used;
use crate::texts::texts;
use crate::tools::plan;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::Value;
use sitedriver::runtime::{Human, LocalFuture};
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::Handle;

const APPROVE_WAIT: Duration = Duration::from_secs(900);

pub struct Person {
    pub site: String,
    pub dry_run: bool,
    pub page: Arc<Page>,
    /// The copies the flow uploads and what the person reads in their place.
    pub copies: Vec<(String, String)>,
    /// Written once they approved.
    pub record: RefCell<Record>,
    /// An application, which the plan has to have room for.
    pub counted: bool,
    /// The place the server gave this application.
    pub reserved: Cell<Option<i64>>,
    /// Why werkright did not let it go out after the approval.
    pub held: RefCell<Option<&'static str>>,
    /// The program's own runtime, the client's connections must outlive the run's.
    pub main: Handle,
}

impl Person {
    fn shown(&self, value: &Value) -> String {
        let text = value.as_str().map_or_else(|| value.to_string(), str::to_string);
        self.copies.iter().fold(text, |text, (copy, name)| text.replace(copy, name))
    }
}

impl Human for Person {
    fn handoff<'a>(&'a self, _kind: &'a str, message: &'a str, timeout: Duration) -> LocalFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let body = page::line(message) + &page::line(texts().in_browser);
            match self.page.ask(self.site.clone(), body, texts().done, texts().cancel, timeout).await? {
                true => Ok(()),
                false => Err("the person cancelled".into()),
            }
        })
    }

    fn approve<'a>(&'a self, fields: &'a Value, screenshot: Option<&'a str>) -> LocalFuture<'a, Result<bool, String>> {
        Box::pin(async move {
            let (note, yes) = if self.dry_run { (texts().dry_run, texts().looks_right) } else { (texts().exactly_this, texts().approve) };
            let rows = fields.as_object().into_iter().flatten().map(|(k, v)| (k.as_str(), self.shown(v)));
            let body = page::strong(note) + &page::values(rows, screenshot.filter(|s| BASE64.decode(s).is_ok()));
            let title = format!("{} {}", texts().approval_for, self.site);
            let approved = self.page.ask(title, body, yes, texts().decline, APPROVE_WAIT).await?;
            if approved && !self.dry_run {
                if self.counted {
                    match self.main.spawn(plan::reserve_apply()).await.map_err(|e| e.to_string())? {
                        Ok(id) => self.reserved.set(Some(id)),
                        Err(e) => {
                            let full = e.is::<Used>();
                            *self.held.borrow_mut() = Some(if full { texts().used_up } else { texts().not_reached });
                            return Err(format!("nothing was sent, {e:#}"));
                        }
                    }
                }
                let mut record = self.record.borrow_mut();
                record.values = fields.as_object().into_iter().flatten().map(|(k, v)| (k.clone(), self.shown(v).into())).collect::<serde_json::Map<_, _>>().into();
                record.state = State::Approved;
                record.save().map_err(|e| format!("{e:#}"))?;
                self.page.approve();
            }
            Ok(approved)
        })
    }
}
