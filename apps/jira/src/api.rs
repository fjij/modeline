//! Talks to Jira with fetch, through the local proxy. Each call starts its request right away, so starting
//! several before awaiting any runs them side by side.

use std::future::Future;

use modeline::web::fetch;

use crate::jira;

/// Calls `path` on the proxy at `proxy`. The answer is its text, or what went wrong in a line.
pub fn call(proxy: &str, method: &str, path: &str, body: Option<&str>) -> impl Future<Output = Result<String, String>> {
    let sent = fetch(method, &format!("{proxy}{path}"), &[("Accept", "application/json")], body);
    let proxy = proxy.to_string();
    async move {
        // A fetch only fails outright when nothing answers.
        let reply = sent.await.map_err(|_| format!("Can't reach the Jira proxy at {proxy}"))?;
        if reply.ok {
            Ok(reply.text)
        } else {
            Err(format!("{} {}", reply.status, jira::error(&reply.text).unwrap_or(reply.status_text)))
        }
    }
}
