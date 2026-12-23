//! The user's werkright account: sign in with OAuth code and PKCE to a loopback address (RFC 8252), the token in a
//! file only the user can read, and calls to the account through the website's agent routes.

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// How long `login` waits for the user to approve in the browser.
const LOGIN_WAIT: Duration = Duration::from_secs(300);

pub fn site() -> String {
    std::env::var("WERKRIGHT_URL").unwrap_or_else(|_| "https://werkright.com".into()).trim_end_matches('/').to_string()
}

/// The agent's own folder: the token and the browser profile.
pub fn home() -> Result<PathBuf> {
    Ok(dirs::config_dir().context("no config directory")?.join("werkright"))
}

fn token_file() -> Result<PathBuf> {
    Ok(home()?.join("token"))
}

pub fn random() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| anyhow!("no randomness: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn token() -> Result<String> {
    let path = token_file()?;
    std::fs::read_to_string(&path).map(|t| t.trim().to_string()).map_err(|_| anyhow!("not signed in, run `werkright login`"))
}

fn save_token(token: &str) -> Result<()> {
    let path = token_file()?;
    std::fs::create_dir_all(path.parent().context("token path")?)?;
    std::fs::write(&path, token)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub fn logout() -> Result<()> {
    let path = token_file()?;
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

pub fn signed_in() -> bool {
    token().is_ok()
}

/// Opens the website to approve this agent and waits for the code on a loopback port.
pub async fn login() -> Result<()> {
    let verifier = random()?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random()?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let redirect = format!("http://127.0.0.1:{}/callback", listener.local_addr()?.port());
    let name = gethostname::gethostname().to_string_lossy().into_owned();
    let mut url = reqwest::Url::parse(&format!("{}/{}/agent", site(), locale()))?;
    url.query_pairs_mut()
        .append_pair("code_challenge", &challenge)
        .append_pair("redirect_uri", &redirect)
        .append_pair("state", &state)
        .append_pair("name", &name);
    eprintln!("Approve this agent in your browser:\n{url}");
    if open::that(url.as_str()).is_err() {
        eprintln!("Open the link above yourself.");
    }
    let code = tokio::time::timeout(LOGIN_WAIT, callback(&listener, &state)).await.map_err(|_| anyhow!("no approval within 5 minutes"))??;
    let answer: Value = reqwest::Client::new()
        .post(format!("{}/agent/token", site()))
        .json(&serde_json::json!({ "code": code, "code_verifier": verifier, "redirect_uri": redirect }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let token = answer["access_token"].as_str().context("no access_token in the answer")?;
    save_token(token)?;
    eprintln!("Signed in. The token is in {}", token_file()?.display());
    Ok(())
}

/// The website's language for the approval page, German for a German system.
pub fn locale() -> &'static str {
    let lang = std::env::var("LC_ALL").or_else(|_| std::env::var("LANG")).unwrap_or_default();
    if lang.starts_with("de") { "de" } else { "en" }
}

/// Answers the browser's redirect and returns the code once the state matches.
async fn callback(listener: &TcpListener, state: &str) -> Result<String> {
    loop {
        let (mut stream, _) = listener.accept().await?;
        let mut buf = vec![0u8; 8192];
        let n = stream.read(&mut buf).await?;
        let request = String::from_utf8_lossy(&buf[..n]);
        let path = request.split_whitespace().nth(1).unwrap_or("/");
        let url = reqwest::Url::parse(&format!("http://127.0.0.1{path}"))?;
        let param = |key: &str| url.query_pairs().find(|(k, _)| k == key).map(|(_, v)| v.into_owned());
        let ok = url.path() == "/callback" && param("state").as_deref() == Some(state);
        let declined = ok && param("error").is_some();
        let body = match (ok, declined) {
            (_, true) => "The agent was not connected. You can close this tab.",
            (true, _) => "werkright agent connected. You can close this tab.",
            _ => "Unexpected request.",
        };
        let response = format!("HTTP/1.1 200 OK\r\ncontent-type: text/plain; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        stream.write_all(response.as_bytes()).await?;
        if declined {
            bail!("the connection was declined on the website, nothing was connected");
        }
        if ok && let Some(code) = param("code") {
            return Ok(code);
        }
    }
}

/// One call to the account through the website, the answer as JSON (null for none).
pub async fn call(method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value> {
    send(method, path, body).await?.context("404 Not Found")
}

/// Reads from the account, none for what it does not have.
pub async fn find(path: &str) -> Result<Option<Value>> {
    send(reqwest::Method::GET, path, None).await
}

async fn send(method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Option<Value>> {
    let mut request = reqwest::Client::new().request(method, format!("{}/agent/v1/me{path}", site())).bearer_auth(token()?);
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await?;
    let status = response.status();
    let text = response.text().await?;
    if status == reqwest::StatusCode::UNAUTHORIZED {
        bail!("the account refused the token, run `werkright login` again");
    }
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        bail!("{status}: {text}");
    }
    Ok(Some(if text.is_empty() { Value::Null } else { serde_json::from_str(&text)? }))
}

/// The reference a mail is kept under: a hash of its Message-ID, so the ID itself never leaves this machine.
pub fn mail_ref(message_id: &str) -> String {
    let id = message_id.trim().trim_start_matches('<').trim_end_matches('>');
    format!("mail:{}", &hex(&Sha256::digest(id.as_bytes()))[..32])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
