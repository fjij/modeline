//! Talks to GitHub with fetch. Each call starts its request right away, so starting several
//! before awaiting any runs them side by side.

use std::future::Future;

use modeline::web::{demo, fetch, Reply};

pub const JSON: &str = "application/vnd.github+json";
/// Bodies in both markdown and GitHub's HTML, whose image links are signed so images from private repos load.
pub const FULL: &str = "application/vnd.github.full+json";

pub fn call(token: &str, method: &str, url: &str, body: Option<&str>) -> impl Future<Output = Result<String, String>> {
    finish(send(token, method, url, body, JSON))
}

pub fn get(token: &str, url: &str, accept: &str) -> impl Future<Output = Result<String, String>> {
    finish(send(token, "GET", url, None, accept))
}

/// A file's contents as plain text, from a /contents URL.
pub fn raw(token: &str, url: &str) -> impl Future<Output = Result<String, String>> {
    finish(send(token, "GET", url, None, "application/vnd.github.raw+json"))
}

async fn finish(sent: impl Future<Output = Result<Reply, String>>) -> Result<String, String> {
    let reply = sent.await?;
    if reply.ok {
        Ok(reply.text)
    } else {
        let message: serde_json::Value = serde_json::from_str(&reply.text).unwrap_or_default();
        Err(format!("{} {}", reply.status, message["message"].as_str().unwrap_or(&reply.status_text)))
    }
}

/// Every request goes through here. A demo answers it from its sample data, and nothing is sent.
fn send(token: &str, method: &str, url: &str, body: Option<&str>, accept: &str) -> impl Future<Output = Result<Reply, String>> {
    let sent = (!demo()).then(|| fetch(method, url, &[("Authorization", &format!("Bearer {token}")), ("Accept", accept)], body));
    let sample = sent.is_none().then(|| crate::demo::reply(method, url, body));
    async move {
        match (sent, sample) {
            (Some(sent), _) => sent.await,
            (None, sample) => sample.ok_or_else(String::new),
        }
    }
}

/// Every page of a list endpoint, up to `max` pages. `url` must already have a query string with per_page.
/// The first page is asked for right away, like any other call. Each page after it waits for the one before,
/// which says whether there's more.
pub fn pages(token: &str, url: &str, per_page: usize, max: usize, accept: &str) -> impl Future<Output = Result<Vec<String>, String>> {
    let first = get(token, &format!("{url}&page=1"), accept);
    let (token, url, accept) = (token.to_string(), url.to_string(), accept.to_string());
    async move {
        let full = |text: &str| serde_json::from_str::<Vec<serde_json::Value>>(text).map_or(0, |items| items.len()) >= per_page;
        let mut pages = vec![first.await?];
        while pages.len() < max && pages.last().is_some_and(|last| full(last)) {
            pages.push(get(&token, &format!("{url}&page={}", pages.len() + 1), &accept).await?);
        }
        Ok(pages)
    }
}
