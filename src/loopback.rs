//! The one local web server, for the sign in's redirect and the pages a person answers. Loopback only, and only for
//! requests a page of its own address sent.

use anyhow::Result;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// Browsers open spare connections that never send a request, each is read beside the others.
const READ_WAIT: Duration = Duration::from_secs(10);
const HEAD_LIMIT: usize = 65_536;

pub struct Loopback {
    /// `http://127.0.0.1:<port>`.
    pub origin: String,
    requests: mpsc::Receiver<Request>,
    accepting: JoinHandle<()>,
}

pub struct Request {
    pub method: String,
    pub path: String,
    stream: TcpStream,
}

impl Loopback {
    pub async fn open() -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let origin = format!("http://{}", listener.local_addr()?);
        let (sender, requests) = mpsc::channel(16);
        let own = origin.clone();
        let accepting = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                };
                let (sender, own) = (sender.clone(), own.clone());
                tokio::spawn(async move {
                    if let Ok(Some(request)) = tokio::time::timeout(READ_WAIT, Request::read(stream, &own)).await {
                        let _ = sender.send(request).await;
                    }
                });
            }
        });
        Ok(Self { origin, requests, accepting })
    }

    pub async fn next(&mut self) -> Option<Request> {
        self.requests.recv().await
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        self.accepting.abort();
    }
}

impl Request {
    /// None for a request that names another host or comes from another site's page.
    async fn read(mut stream: TcpStream, own: &str) -> Option<Self> {
        let mut head = Vec::new();
        let mut buf = [0u8; 4096];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buf).await.ok()?;
            if n == 0 || head.len() > HEAD_LIMIT {
                return None;
            }
            head.extend_from_slice(&buf[..n]);
        }
        let head = String::from_utf8_lossy(&head);
        let mut lines = head.lines();
        let mut words = lines.next()?.split_whitespace();
        let (method, path) = (words.next()?.to_string(), words.next()?.to_string());
        let mut host = false;
        for (name, value) in lines.filter_map(|l| l.split_once(':')) {
            match (name.to_ascii_lowercase().as_str(), value.trim()) {
                ("host", v) => host = own.strip_prefix("http://") == Some(v),
                ("origin", v) if v != own => return None,
                _ => {}
            }
        }
        host.then_some(Self { method, path, stream })
    }

    /// `headers` are whole lines, each with its line end.
    pub async fn answer(mut self, status: &str, headers: &str, html: &str) {
        let head = format!(
            "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\ncache-control: no-store\r\nx-frame-options: DENY\r\ncontent-security-policy: default-src 'none'; style-src 'unsafe-inline'; img-src data:\r\n{headers}connection: close\r\n\r\n",
            html.len()
        );
        let _ = self.stream.write_all(head.as_bytes()).await;
        let _ = self.stream.write_all(html.as_bytes()).await;
        let _ = self.stream.shutdown().await;
    }
}
