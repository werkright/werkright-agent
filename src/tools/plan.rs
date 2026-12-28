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
        "price": "10 EUR a month plus the VAT of the user's country, with VAT that is 11.90 EUR in Germany, 12 EUR in Austria, 10.81 EUR in Switzerland and 12 EUR in the United Kingdom, elsewhere the payment page shows the sum. Name the user the sum with VAT. Renews every month, can be cancelled any time to the end of the paid month",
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
        bail!("nothing was filled in or sent, {}", account::Used);
    }
    Ok(())
}

/// Counts the application the person just approved, before it is sent. Another machine may have taken the last one while
/// they read.
pub async fn reserve_apply() -> Result<i64> {
    account::call(Method::POST, "/applies/reserve", None).await?["id"].as_i64().context("werkright did not count the application")
}

/// Gives it back when nothing was sent after all.
pub async fn release_apply(id: i64) {
    if let Err(e) = account::call(Method::DELETE, &format!("/applies/{id}"), None).await {
        eprintln!("the application that was not sent still counts: {e}");
    }
}
