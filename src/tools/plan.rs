//! The user's werkright plan: what it allows, the payment page and the way out.

use crate::account;
use crate::texts::locale;
use anyhow::{Context, Result, bail};
use reqwest::Method;
use serde_json::{Value, json};

pub async fn status() -> Result<Value> {
    account::call(Method::GET, "/plan", None).await
}

/// The payment page's address. The person pays there, never the assistant.
pub async fn subscribe() -> Result<Value> {
    if status().await?["available"] != true {
        bail!("werkright has no paid plan yet, everything is free");
    }
    let page = account::call(Method::POST, "/plan/checkout", Some(json!({ "locale": locale() }))).await?;
    Ok(json!({
        "url": page["url"],
        "price": "10 EUR a month including VAT, renews every month, can be cancelled any time to the end of the paid month",
        "withdrawal": "14 days, everything is refunded",
        "terms": format!("{}/{}", account::site(), if locale() == "de" { "de/nutzungsbedingungen" } else { "en/terms" }),
        "next": "Show the user the price, the terms and this address. They open it and pay there themselves, never fill in or press anything on that page for them. Ask plan_status afterwards"
    }))
}

pub async fn cancel() -> Result<Value> {
    if status().await?["pro"] != true {
        bail!("the user has no paid plan");
    }
    account::call(Method::POST, "/plan/cancel", None).await
}

/// Stops an application the free plan does not hold any more, before anything is filled in.
pub async fn admit_apply() -> Result<()> {
    let plan = status().await?;
    // Null means no limit, a missing value that this version does not know the answer.
    let left = plan.get("applies_left").context("the plan's answer names no limit, is there a newer version of the agent?")?;
    if left.as_u64() == Some(0) {
        bail!("the free plan's applications through the agent are used up for the running 24 hours. Nothing was filled in or sent. The user can apply by hand on the job's page, wait, or look at werkright Pro in their settings");
    }
    Ok(())
}

/// Counts a sent application. A failure must not look as if the application had failed.
pub async fn count_apply() {
    if let Err(e) = account::call(Method::POST, "/applies", None).await {
        eprintln!("the sent application was not counted: {e}");
    }
}
