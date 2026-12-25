//! The person a flow pauses for, asked on a page this machine serves to their own browser, so it works
//! with every MCP client. No tool answers for them, and the page's address is only printed when no browser opens.

use crate::account::{locale, random};
use crate::texts::texts;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::Value;
use sitedriver::runtime::{Human, LocalFuture};
use std::cell::Cell;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const APPROVE_WAIT: Duration = Duration::from_secs(900);
/// Browsers open spare connections that never send a request.
const READ_WAIT: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Person {
    pub site: String,
    pub dry_run: bool,
    /// Set once the person approved, from then on a failed run may still have sent something.
    pub approved: Cell<bool>,
    /// Set when they cancelled or declined, which is no fault of the flow.
    pub refused: Cell<bool>,
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The path of the request a connection sends, none for a connection that stays silent.
async fn request(stream: &mut TcpStream) -> Option<(String, String)> {
    let mut head = Vec::new();
    let mut buf = [0u8; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < 65_536 {
        match tokio::time::timeout(READ_WAIT, stream.read(&mut buf)).await {
            Ok(Ok(n)) if n > 0 => head.extend_from_slice(&buf[..n]),
            _ => return None,
        }
    }
    let text = String::from_utf8_lossy(&head);
    let mut words = text.split_whitespace();
    Some((words.next()?.to_string(), words.next()?.to_string()))
}

/// Opens a page with `body` and the two buttons, returns whether the person pressed the first one.
async fn ask(title: &str, body: &str, yes: &str, no: &str, wait: Duration) -> Result<bool, String> {
    let secret = random().map_err(|e| e.to_string())?;
    let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|e| e.to_string())?;
    let url = format!("http://{}/{secret}", listener.local_addr().map_err(|e| e.to_string())?);
    let page = |inner: &str| {
        format!(
            "<!doctype html><html lang=\"{}\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>{title}</title><style>{STYLE}</style><main><h1>{title}</h1>{inner}</main></html>",
            locale()
        )
    };
    let form = page(&format!(
        "{body}<form method=\"post\"><button formaction=\"/{secret}/yes\">{yes}</button><button class=\"no\" formaction=\"/{secret}/no\">{no}</button></form>"
    ));
    let thanks = page(&format!("<p>{}</p>", texts().thanks));
    if open::that(&url).is_err() {
        eprintln!("Open this page to answer: {url}");
    }
    let answered = async {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { continue };
            let Some((method, path)) = request(&mut stream).await else { continue };
            let answer = match (method.as_str(), path.strip_prefix(&format!("/{secret}"))) {
                ("POST", Some("/yes")) => Some(true),
                ("POST", Some("/no")) => Some(false),
                _ => None,
            };
            let (status, html) = match (&answer, path == format!("/{secret}")) {
                (Some(_), _) => ("200 OK", thanks.as_str()),
                (None, true) => ("200 OK", form.as_str()),
                (None, false) => ("404 Not Found", ""),
            };
            let head = format!(
                "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\ncache-control: no-store\r\nx-frame-options: DENY\r\nconnection: close\r\n\r\n",
                html.len()
            );
            let _ = stream.write_all(head.as_bytes()).await;
            let _ = stream.write_all(html.as_bytes()).await;
            let _ = stream.shutdown().await;
            if let Some(a) = answer {
                return a;
            }
        }
    };
    tokio::time::timeout(wait, answered).await.map_err(|_| format!("no answer within {} minutes", wait.as_secs() / 60))
}

fn rows(fields: &Value) -> String {
    let row = |(k, v): (&String, &Value)| format!("<dt>{}</dt><dd>{}</dd>", escape(k), escape(&v.as_str().map_or_else(|| v.to_string(), str::to_string)));
    format!("<dl>{}</dl>", fields.as_object().into_iter().flatten().map(row).collect::<String>())
}

/// Shows `fields` word for word and asks whether they may be sent.
pub async fn confirm(title: &str, note: &str, fields: &Value, yes: &str, no: &str) -> Result<bool, String> {
    ask(&escape(title), &format!("<p><b>{}</b></p>{}", escape(note), rows(fields)), yes, no, APPROVE_WAIT).await
}

impl Human for Person {
    fn handoff<'a>(&'a self, _kind: &'a str, message: &'a str, timeout: Duration) -> LocalFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let hint = texts().in_browser;
            let body = format!("<p>{}</p><p>{hint}</p>", escape(message));
            match ask(&escape(&self.site), &body, texts().done, texts().cancel, timeout).await? {
                true => Ok(()),
                false => {
                    self.refused.set(true);
                    Err("the person cancelled".into())
                }
            }
        })
    }

    fn approve<'a>(&'a self, fields: &'a Value, screenshot: Option<&'a str>) -> LocalFuture<'a, Result<bool, String>> {
        Box::pin(async move {
            let note = if self.dry_run {
                texts().dry_run
            } else {
                texts().exactly_this
            };
            let shot = screenshot.filter(|s| BASE64.decode(s).is_ok()).map(|s| format!("<img alt=\"\" src=\"data:image/png;base64,{s}\">")).unwrap_or_default();
            let title = format!("{} {}", texts().approval_for, escape(&self.site));
            let yes = if self.dry_run { texts().looks_right } else { texts().approve };
            let approved = ask(&title, &format!("<p><b>{note}</b></p>{}{shot}", rows(fields)), yes, texts().decline, APPROVE_WAIT).await?;
            self.approved.set(approved);
            self.refused.set(!approved);
            Ok(approved)
        })
    }
}

const STYLE: &str = include_str!("approval.css");
