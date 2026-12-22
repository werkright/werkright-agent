//! The person a flow pauses for, asked on a page this machine serves to their own browser, so it works
//! with every MCP client. No tool answers for them, and the page's address is only printed when no browser opens.

use crate::account::{locale, random};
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

pub fn say(de: &'static str, en: &'static str) -> &'static str {
    if locale() == "de" { de } else { en }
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
    let thanks = page(&format!("<p>{}</p>", say("Danke. Du kannst diesen Tab schließen.", "Thank you. You can close this tab.")));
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
            let hint = say("Mach das im Browserfenster von werkright, dann hier weiter.", "Do this in the werkright browser window, then continue here.");
            let body = format!("<p>{}</p><p>{hint}</p>", escape(message));
            match ask(&escape(&self.site), &body, say("Erledigt, weiter", "Done, continue"), say("Abbrechen", "Cancel"), timeout).await? {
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
                say("Probelauf, es wird nichts gesendet.", "Dry run, nothing will be sent.")
            } else {
                say("Genau das wird gesendet, sobald du zustimmst.", "Exactly this is sent once you approve.")
            };
            let shot = screenshot.filter(|s| BASE64.decode(s).is_ok()).map(|s| format!("<img alt=\"\" src=\"data:image/png;base64,{s}\">")).unwrap_or_default();
            let title = format!("{} {}", say("Freigabe für", "Approval for"), escape(&self.site));
            let yes = if self.dry_run { say("Passt so", "Looks right") } else { say("Zustimmen und senden", "Approve and send") };
            let approved = ask(&title, &format!("<p><b>{note}</b></p>{}{shot}", rows(fields)), yes, say("Ablehnen", "Decline"), APPROVE_WAIT).await?;
            self.approved.set(approved);
            self.refused.set(!approved);
            Ok(approved)
        })
    }
}

const STYLE: &str = "body{font:16px/1.5 system-ui,sans-serif;margin:0;background:#f6f6f6;color:#111}main{max-width:44rem;margin:2rem auto;padding:2rem;background:#fff;border-radius:12px}\
dt{color:#666;font-size:.875rem;margin-top:.75rem}dd{margin:0;white-space:pre-wrap;overflow-wrap:anywhere}img{max-width:100%;margin-top:1.5rem;border:1px solid #ddd}\
form{display:flex;gap:.75rem;margin-top:1.5rem;position:sticky;bottom:0;background:#fff;padding:1rem 0}button{font:inherit;padding:.6rem 1.2rem;border-radius:8px;border:1px solid #111;background:#111;color:#fff;cursor:pointer}\
.no{background:#fff;color:#111}";
