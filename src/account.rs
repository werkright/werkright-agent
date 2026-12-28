//! The user's werkright account: sign in with OAuth code and PKCE to a loopback address (RFC 8252), the token in a
//! file only the user can read, and calls to the account through the website's agent routes.

use crate::browser::page::{self, Page, secret};
use crate::loopback::{Loopback, Request};
use crate::texts::{locale, texts};
use crate::tools::report;
use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::Duration;

pub static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    let builder = reqwest::Client::builder().user_agent(concat!("werkright-agent/", env!("CARGO_PKG_VERSION"))).connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(40));
    builder.build().unwrap_or_default()
});

/// How long `login` waits for the user to approve in the browser.
const LOGIN_WAIT: Duration = Duration::from_secs(300);
/// How long `werkright login` stays for the question that follows on the same page.
const QUESTION_WAIT: Duration = Duration::from_secs(120);

pub fn site() -> String {
    std::env::var("WERKRIGHT_URL").unwrap_or_else(|_| "https://werkright.com".into()).trim_end_matches('/').to_string()
}

/// The agent's own folder: the token, the browser profile, the daily run and the record of what was sent.
pub fn home() -> Result<PathBuf> {
    let folder = dirs::config_dir().context("no config directory")?.join("werkright");
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

fn token_file() -> Result<PathBuf> {
    Ok(home()?.join("token"))
}

fn token() -> Result<String> {
    let path = token_file()?;
    std::fs::read_to_string(&path).map(|t| t.trim().to_string()).map_err(|_| anyhow!("not signed in to werkright, call account_sign_in or run `werkright login` in a terminal"))
}

fn save_token(token: &str) -> Result<()> {
    let mut options = std::fs::File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(token_file()?)?.write_all(token.as_bytes())?;
    Ok(())
}

pub fn logout() -> Result<()> {
    let path = token_file()?;
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

/// Whether a token is here, not whether it still works.
pub fn has_token() -> bool {
    token().is_ok()
}

/// Asks the website whether the token still works.
pub async fn check() -> Result<()> {
    send(CLIENT.get(format!("{}/agent/v1/me/plan", site())).timeout(Duration::from_secs(10))).await?;
    Ok(())
}

/// Opens the website to approve this agent and waits for the code on a loopback port. `terminal` when the person can read
/// the address there and open it themselves.
pub async fn login(terminal: bool) -> Result<()> {
    let random = || secret().map_err(anyhow::Error::msg);
    let verifier = random()?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random()?;
    let mut server = Loopback::open().await?;
    let redirect = format!("{}/callback", server.origin);
    let name = gethostname::gethostname().to_string_lossy().into_owned();
    let mut url = reqwest::Url::parse(&format!("{}/{}/agent", site(), locale()))?;
    url.query_pairs_mut()
        .append_pair("code_challenge", &challenge)
        .append_pair("redirect_uri", &redirect)
        .append_pair("state", &state)
        .append_pair("name", &name);
    eprintln!("{}\n{url}", texts().login);
    if let Err(e) = page::open(url.as_str()).await {
        if !terminal {
            bail!(e);
        }
        eprintln!("{}", texts().login_by_hand);
    }
    let (code, tab) = tokio::time::timeout(LOGIN_WAIT, callback(&mut server, &state)).await.map_err(|_| anyhow!("no approval within 5 minutes"))??;
    let exchange = async {
        let body = json!({ "code": code, "code_verifier": verifier, "redirect_uri": redirect });
        let answer: Value = CLIENT.post(format!("{}/agent/token", site())).json(&body).send().await?.error_for_status()?.json().await?;
        save_token(answer["access_token"].as_str().context("no access_token in the answer")?)
    };
    let done = exchange.await;
    if let Err(e) = done {
        tab.answer("200 OK", "", &page::line(texts().login_failed)).await;
        return Err(e);
    }
    eprintln!("{} {}", texts().signed_in, token_file()?.display());
    let page = Page::new(texts().agent_title.into());
    page.end(texts().agent_title, page::line(texts().connected));
    page.take(tab).await.map_err(anyhow::Error::msg)?;
    let asked = tokio::spawn(async move {
        report::consent(&page).await;
        page.told().await;
    });
    // The assistant goes on at once, a command in the terminal would take the page with it.
    if terminal {
        let _ = tokio::time::timeout(QUESTION_WAIT, asked).await;
    }
    Ok(())
}

/// The code from the browser's redirect once the state matches, and the tab that waits for an answer.
async fn callback(server: &mut Loopback, state: &str) -> Result<(String, Request)> {
    while let Some(request) = server.next().await {
        let url = reqwest::Url::parse(&format!("http://127.0.0.1{}", request.path))?;
        let param = |key: &str| url.query_pairs().find(|(k, _)| k == key).map(|(_, v)| v.into_owned());
        if url.path() != "/callback" || param("state").as_deref() != Some(state) {
            request.answer("404 Not Found", "", "").await;
        } else if param("error").is_some() {
            request.answer("200 OK", "", &page::line(texts().not_connected)).await;
            bail!("the connection was declined on the website, nothing was connected");
        } else if let Some(code) = param("code") {
            return Ok((code, request));
        }
    }
    bail!("the local address for the sign in was closed")
}

/// The free plan holds no more of this.
#[derive(Debug)]
pub struct Used;

impl std::fmt::Display for Used {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("the free plan's applications through the agent are used up for the running 24 hours. The user can apply by hand on the job's page, wait, or look at werkright Pro in their settings")
    }
}

impl std::error::Error for Used {}

/// One call to the account through the website, the answer as JSON (null for none).
pub async fn call(method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value> {
    let mut request = CLIENT.request(method, format!("{}/agent/v1/me{path}", site()));
    if let Some(body) = body {
        request = request.json(&body);
    }
    send(request).await?.context("werkright does not have this, 404 Not Found")
}

/// Reads from the account, none for what it does not have.
pub async fn find(path: &str) -> Result<Option<Value>> {
    send(CLIENT.get(format!("{}/agent/v1/me{path}", site()))).await
}

async fn send(request: reqwest::RequestBuilder) -> Result<Option<Value>> {
    let response = request.bearer_auth(token()?).send().await.context("werkright.com was not reached")?;
    let status = response.status();
    let text = response.text().await?;
    if status == reqwest::StatusCode::UNAUTHORIZED {
        bail!("werkright refused the sign in, it was ended or is no longer valid. Call account_sign_in or run `werkright login` in a terminal");
    }
    if status == reqwest::StatusCode::PAYMENT_REQUIRED {
        return Err(Used.into());
    }
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        // A proxy or a maintenance page answers with a whole document.
        let said: String = if text.trim_start().starts_with('<') { "no answer of the API".into() } else { text.chars().take(600).collect() };
        bail!("{status}: {said}");
    }
    Ok(Some(if text.is_empty() { Value::Null } else { serde_json::from_str(&text).context("the answer is no JSON, does a proxy stand between?")? }))
}

/// The reference a mail is kept under: a hash of its Message-ID, so the ID itself never leaves this machine.
pub fn mail_ref(message_id: &str) -> String {
    let id = message_id.trim().trim_start_matches('<').trim_end_matches('>');
    format!("mail:{}", &hex(&Sha256::digest(id.as_bytes()))[..32])
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
