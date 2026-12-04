//! The demo (`?demo` in the address): a made-up GitHub that answers every request the app makes, in the page.
//! Nothing is sent anywhere. Writes change the sample, so what you send shows; a reload brings it back.

use std::cell::RefCell;

use serde_json::{json, Map, Value};
use modeline::web::Reply;

use crate::github::API;
use crate::model::avatar_of;

/// Who the visitor is.
const ME: &str = "you";
const ORG: &str = "modeline-demo";
const GREETER: &str = "modeline-demo/greeter";
const SITE: &str = "modeline-demo/site";
const CODEOWNERS: &str = "* @modeline-demo/core\n/src/ @you\n";
const PEOPLE: [(&str, &str); 6] = [("alice", "Alice Moreau"), ("bob", "Bob Tanaka"), ("carol", "Carol Okafor"), ("dave", "Dave Lindqvist"), ("erin", "Erin Wu"), (ME, "You")];
const TEAMS: [(&str, &str); 2] = [("modeline-demo/core", "Core"), ("modeline-demo/docs", "Docs")];

/// Answers a request from the sample data.
pub fn reply(method: &str, url: &str, body: Option<&str>) -> Reply {
    thread_local!(static DEMO: RefCell<Demo> = RefCell::new(Demo::new(ago)));
    let (status, text) = DEMO.with(|demo| demo.borrow_mut().answer(method, url, body));
    Reply { ok: status < 300, status, status_text: String::new(), text }
}

/// The time `minutes` ago, as GitHub writes times.
fn ago(minutes: u64) -> String {
    js_sys::Date::new(&(js_sys::Date::now() - minutes as f64 * 60_000.0).into()).to_iso_string().into()
}

/// A drawn picture for a GitHub profile picture's address, so a made-up login's picture is never fetched:
/// its first letter on a colour of its own. Other addresses are left alone.
pub fn picture(url: &str) -> String {
    let Some(name) = url.strip_prefix("https://github.com/").and_then(|rest| rest.split(".png").next()) else { return url.to_string() };
    let hue = name.bytes().fold(7u32, |hue, b| (hue * 31 + u32::from(b)) % 360);
    let letter = name.chars().next().unwrap_or('?').to_uppercase();
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='64' height='64'><rect width='64' height='64' fill='hsl({hue},45%,52%)'/>\
         <text x='32' y='44' font-size='34' font-family='sans-serif' text-anchor='middle' fill='white'>{letter}</text></svg>"
    );
    format!("data:image/svg+xml,{}", svg.replace('%', "%25").replace('<', "%3C").replace('>', "%3E").replace(' ', "%20"))
}

/// The sample: each PR with everything GitHub knows about it, and your notifications.
pub struct Demo {
    prs: Vec<Value>,
    notifications: Vec<Value>,
    /// The last id given to something written.
    ids: u64,
    ago: fn(u64) -> String,
}

fn user(login: &str) -> Value {
    json!({ "login": login, "avatar_url": avatar_of(login) })
}

/// A person or a team ("org/slug"), as GraphQL names them.
fn actor(name: &str) -> Value {
    if name.contains('/') { json!({ "combinedSlug": name, "avatarUrl": "" }) } else { json!({ "login": name, "avatarUrl": avatar_of(name) }) }
}

fn request(name: &str, code_owner: bool) -> Value {
    json!({ "asCodeOwner": code_owner, "requestedReviewer": actor(name) })
}

fn opinion(login: &str, state: &str) -> Value {
    json!({ "state": state, "author": actor(login), "onBehalfOf": { "nodes": [] } })
}

fn thread(first: u64, resolved: bool) -> Value {
    json!({ "id": format!("T{first}"), "isResolved": resolved, "comments": { "nodes": [{ "databaseId": first }] } })
}

fn event(kind: &str, by: &str, at: String, more: Value) -> Value {
    let mut event = json!({ "__typename": kind, "createdAt": at, "actor": actor(by) });
    event.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
    event
}

/// A file as GitHub lists it in a PR, from every line of it, each led by ' ' (kept), '+' (added) or '-'
/// (removed): its patch with three lines around each change, and under "content" the new file's text.
fn file(path: &str, marked: &str) -> Value {
    let lines: Vec<(char, &str)> = marked.lines().map(|line| (line.chars().next().unwrap_or(' '), line.get(1..).unwrap_or_default())).collect();
    let changed: Vec<usize> = (0..lines.len()).filter(|&i| lines[i].0 != ' ').collect();
    let shown = |i: usize| changed.iter().any(|&c| i.abs_diff(c) <= 3);
    let count = |range: std::ops::Range<usize>, skip: char| lines[range].iter().filter(|(mark, _)| *mark != skip).count();
    let mut patch = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if !shown(i) {
            i += 1;
            continue;
        }
        let end = (i..lines.len()).find(|&j| !shown(j)).unwrap_or(lines.len());
        // A side with no lines starts at the line before, as git writes it.
        let side = |skip: char| (count(0..i, skip) + usize::from(count(i..end, skip) > 0), count(i..end, skip));
        let ((old, old_n), (new, new_n)) = (side('+'), side('-'));
        patch.push(format!("@@ -{old},{old_n} +{new},{new_n} @@"));
        patch.extend(lines[i..end].iter().map(|(mark, text)| format!("{mark}{text}")));
        i = end;
    }
    let (additions, deletions) = (lines.len() - count(0..lines.len(), '+'), lines.len() - count(0..lines.len(), '-'));
    let status = if additions == lines.len() { "added" } else if deletions == lines.len() { "removed" } else { "modified" };
    let content: Vec<&str> = lines.iter().filter(|(mark, _)| *mark != '-').map(|(_, text)| *text).collect();
    json!({ "filename": path, "sha": format!("blob-{path}"), "status": status, "additions": additions, "deletions": deletions, "patch": patch.join("\n"), "content": content.join("\n") })
}

fn renamed(path: &str, from: &str) -> Value {
    json!({ "filename": path, "previous_filename": from, "sha": format!("blob-{path}"), "status": "renamed", "additions": 0, "deletions": 0 })
}

/// The line of `file`'s new text that holds `text`, counted from 1.
fn line_of(file: &Value, text: &str) -> u64 {
    file["content"].as_str().unwrap_or_default().lines().position(|line| line.contains(text)).map_or(1, |at| at as u64 + 1)
}

fn html_url(repo: &str, number: u64) -> String {
    format!("https://github.com/{repo}/pull/{number}")
}

/// A comment on the line of `file` that holds `text`, in the review `review`. `answers` is the comment it replies to.
fn on_line(id: u64, by: &str, at: String, (file, text): (&Value, &str), body: &str, review: u64, answers: Option<u64>) -> Value {
    json!({ "id": id, "path": file["filename"], "line": line_of(file, text), "side": "RIGHT", "in_reply_to_id": answers, "created_at": at, "user": user(by),
            "body": body, "pull_request_review_id": review, "html_url": "" })
}

impl Demo {
    pub fn new(ago: fn(u64) -> String) -> Self {
        let day = 60 * 24;
        let main = file("src/main.rs", MAIN_RS);
        let lang = file("src/lang.rs", LANG_RS);
        let greet = json!({
            "repo": GREETER, "number": 12, "title": "Greet people in their own language", "author": "alice", "branch": "alice/languages",
            "created": ago(3 * day), "updated": ago(12), "state": "OPEN", "draft": false, "ci": "SUCCESS", "decision": "CHANGES_REQUESTED", "subscription": "SUBSCRIBED",
            "body": GREET_BODY,
            "comments": [
                on_line(101, "carol", ago(2 * day), (&main, "env::var(\"LANG\")"), "Nit: `LC_ALL` should win over `LANG` when both are set.", 201, None),
                on_line(102, "alice", ago(2 * day - 30), (&main, "env::var(\"LANG\")"), "Good catch. I'd rather do that in a follow-up, with tests for the order.", 203, Some(101)),
                on_line(103, "bob", ago(5 * 60), (&lang, "let code"), "This takes `C` and `POSIX` for languages too. They fall through to English, so it works, but say so in a comment.", 202, None),
                on_line(104, "alice", ago(4 * 60), (&lang, "let code"), "Will do. Should it read `LANGUAGE` as well? That one wins over `LANG` on most Linux desktops.", 204, Some(103)),
            ],
            "threads": [thread(101, true), thread(103, false)],
            "said": [
                { "id": 301, "user": user("dave"), "created_at": ago(3 * day - 20), "html_url": "",
                  "body": "Coverage went from 81% to 84%.\n<details>\n  <summary>Files missing coverage</summary>\n\n- src/main.rs (72%): missing lines 21-24\n\n</details>\n" },
            ],
            "reviews": [
                { "id": 201, "user": user("carol"), "state": "APPROVED", "submitted_at": ago(2 * day), "html_url": "", "body": "Looks good to me. One nit about `LC_ALL`, not blocking." },
                { "id": 202, "user": user("bob"), "state": "CHANGES_REQUESTED", "submitted_at": ago(5 * 60), "html_url": "",
                  "body": "Nice and small. Please say what happens with locales that aren't languages before this goes in. See also #15, which touches the same file." },
                { "id": 203, "user": user("alice"), "state": "COMMENTED", "submitted_at": ago(2 * day - 30), "html_url": "", "body": "" },
                { "id": 204, "user": user("alice"), "state": "COMMENTED", "submitted_at": ago(4 * 60), "html_url": "", "body": "" },
            ],
            "events": [
                { "__typename": "PullRequestCommit", "commit": { "oid": "a1b2c3d4e5", "url": "", "messageHeadline": "Greet in the language LANG names", "committedDate": ago(3 * day + 5),
                  "author": { "name": "Alice", "user": actor("alice") } } },
                event("ReviewRequestedEvent", "alice", ago(3 * day - 1), json!({ "requestedReviewer": actor(ME) })),
                event("ReviewRequestedEvent", "alice", ago(3 * day - 2), json!({ "requestedReviewer": actor("modeline-demo/core") })),
                event("LabeledEvent", "bob", ago(2 * day + 60), json!({ "label": { "name": "enhancement" } })),
                event("HeadRefForcePushedEvent", "alice", ago(20), json!({ "beforeCommit": { "abbreviatedOid": "a1b2c3d" }, "afterCommit": { "abbreviatedOid": "f00ba12", "url": "" } })),
                event("CrossReferencedEvent", "dave", ago(12), json!({ "source": { "number": 15, "url": html_url(GREETER, 15), "title": "Retry the name lookup when the directory is slow",
                  "repository": { "nameWithOwner": GREETER } } })),
            ],
            "requests": [request("modeline-demo/core", true), request(ME, true)],
            "opinions": [opinion("carol", "APPROVED"), opinion("bob", "CHANGES_REQUESTED")],
            "files": [file("Cargo.toml", GREET_CARGO), file("README.md", GREET_README), renamed("docs/usage.md", "docs/howto.md"), lang, main, file("tests/languages.rs", LANG_TEST)],
        });
        let lookup = file("src/lookup.rs", LOOKUP_RS);
        let retry = json!({
            "repo": GREETER, "number": 15, "title": "Retry the name lookup when the directory is slow", "author": "dave", "branch": "dave/retry-lookup",
            "created": ago(day), "updated": ago(5 * 60), "state": "OPEN", "draft": false, "ci": "FAILURE", "decision": "REVIEW_REQUIRED", "subscription": "SUBSCRIBED",
            "body": "The directory times out a few times a day, and we give up on the first try.\n\nThis tries three times, waiting twice as long before each one.\n\n- [x] unit test\n- [ ] try it against the real directory",
            "comments": [on_line(111, "erin", ago(6 * 60), (&lookup, "for attempt"), "Three tries can add up to 700 ms. Is that fine for the command line?", 211, None)],
            "threads": [thread(111, false)],
            "said": [{ "id": 311, "user": user("dave"), "created_at": ago(5 * 60), "html_url": "", "body": "CI fails in the network test, which is flaky on `main` too. Looking into it." }],
            "reviews": [{ "id": 211, "user": user("erin"), "state": "COMMENTED", "submitted_at": ago(6 * 60), "html_url": "", "body": "" }],
            "events": [
                { "__typename": "PullRequestCommit", "commit": { "oid": "9c8d7e6f5a", "url": "", "messageHeadline": "Retry the lookup with backoff", "committedDate": ago(day + 10),
                  "author": { "name": "Dave", "user": actor("dave") } } },
                event("ReviewRequestedEvent", "dave", ago(day - 1), json!({ "requestedReviewer": actor(ME) })),
            ],
            "requests": [request(ME, true)], "opinions": [],
            "files": [lookup],
        });
        let dark = json!({
            "repo": SITE, "number": 4, "title": "Add a dark theme", "author": "carol", "branch": "carol/dark-theme",
            "created": ago(2 * day), "updated": ago(90), "state": "OPEN", "draft": false, "ci": "PENDING", "decision": "REVIEW_REQUIRED", "subscription": "UNSUBSCRIBED",
            "body": "Follows the system setting. No switch yet.\n\n| | Light | Dark |\n|---|---|---|\n| Background | `#ffffff` | `#111417` |\n| Text | `#1b1f24` | `#e6e8eb` |",
            "comments": [], "threads": [], "said": [], "reviews": [],
            "events": [event("ReviewRequestedEvent", "carol", ago(2 * day - 1), json!({ "requestedReviewer": actor(ME) }))],
            "requests": [request(ME, false)], "opinions": [],
            "files": [file("index.html", SITE_HTML), file("style.css", SITE_CSS)],
        });
        let config = file("src/config.rs", CONFIG_RS);
        let mine = json!({
            "repo": GREETER, "number": 9, "title": "Read the greeting from a config file", "author": ME, "branch": "you/config-file",
            "created": ago(4 * day), "updated": ago(40), "state": "OPEN", "draft": false, "ci": "SUCCESS", "decision": "APPROVED", "subscription": "SUBSCRIBED",
            "body": "Lets a team set its own greeting in `greeter.toml`.\n\n```toml\ngreeting = \"Ahoy\"\n```\n\nCloses #3.",
            "comments": [on_line(121, "bob", ago(50), (&config, "unwrap_or_default"), "Should a file that's there but unreadable be an error? This reads it as empty.", 222, None)],
            "threads": [thread(121, false)],
            "said": [],
            "reviews": [
                { "id": 221, "user": user("alice"), "state": "APPROVED", "submitted_at": ago(40), "html_url": "", "body": "Works for me. Tried it with our team's file." },
                { "id": 222, "user": user("bob"), "state": "COMMENTED", "submitted_at": ago(50), "html_url": "", "body": "" },
            ],
            "events": [
                { "__typename": "PullRequestCommit", "commit": { "oid": "5e4d3c2b1a", "url": "", "messageHeadline": "Read the greeting from greeter.toml", "committedDate": ago(4 * day + 5),
                  "author": { "name": "You", "user": actor(ME) } } },
                event("ReviewRequestedEvent", ME, ago(4 * day - 1), json!({ "requestedReviewer": actor("alice") })),
            ],
            "requests": [], "opinions": [opinion("alice", "APPROVED")],
            "files": [config],
        });
        let footer = json!({
            "repo": SITE, "number": 7, "title": "Fix the broken link in the footer", "author": ME, "branch": "you/footer-link",
            "created": ago(3 * 60), "updated": ago(3 * 60), "state": "OPEN", "draft": true, "ci": "PENDING", "decision": "REVIEW_REQUIRED", "subscription": "SUBSCRIBED",
            "body": "", "comments": [], "threads": [], "said": [], "reviews": [], "events": [], "requests": [], "opinions": [],
            "files": [file("footer.html", FOOTER_HTML)],
        });
        let note = |id: &str, repo: &str, number: u64, kind: &str, reason: &str, title: &str, unread: bool, at: String| {
            let path = if kind == "Issue" { "issues" } else { "pulls" };
            json!({ "id": id, "reason": reason, "unread": unread, "updated_at": at, "subject": { "title": title, "url": format!("{API}/repos/{repo}/{path}/{number}"), "type": kind },
                    "repository": { "full_name": repo, "html_url": format!("https://github.com/{repo}") } })
        };
        let notifications = vec![
            note("n1", GREETER, 12, "PullRequest", "review_requested", "Greet people in their own language", true, ago(12)),
            note("n2", GREETER, 9, "PullRequest", "author", "Read the greeting from a config file", true, ago(40)),
            note("n3", GREETER, 3, "Issue", "mention", "Crash when the name is empty", true, ago(2 * 60)),
            note("n4", GREETER, 15, "PullRequest", "review_requested", "Retry the name lookup when the directory is slow", false, ago(5 * 60)),
        ];
        Demo { prs: vec![greet, retry, dark, mine, footer], notifications, ids: 1000, ago }
    }

    /// The status and body GitHub would answer `method` on `url` with.
    pub fn answer(&mut self, method: &str, url: &str, body: Option<&str>) -> (u16, String) {
        let rest = url.strip_prefix(API).unwrap_or(url);
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let body: Value = body.and_then(|body| serde_json::from_str(body).ok()).unwrap_or_default();
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        // Nothing here is long enough for a second page.
        let first_page = query.split('&').all(|part| part.strip_prefix("page=").is_none_or(|page| page == "1"));
        let answer = match (method, parts.as_slice()) {
            ("GET", ["user"]) => Some(json!({ "login": ME })),
            ("GET", ["user", "teams"]) => Some(json!([{ "slug": "core", "organization": { "login": ORG } }])),
            ("GET", ["notifications"]) => Some(Value::Array(self.notifications.clone())),
            ("DELETE", ["notifications", "threads", id]) => {
                self.notifications.retain(|note| note["id"] != *id);
                return (205, String::new());
            }
            ("POST", ["graphql"]) => Some(self.graphql(body["query"].as_str().unwrap_or_default())),
            ("GET", ["repos", owner, name, "contents", path @ ..]) => {
                let head = query.split('&').find_map(|part| part.strip_prefix("ref=")).unwrap_or_default();
                let files = self.prs.iter().filter(|pr| pr["repo"] == format!("{owner}/{name}") && sha(pr) == head).flat_map(|pr| pr["files"].as_array().into_iter().flatten());
                match files.into_iter().find(|file| file["filename"] == path.join("/")) {
                    Some(file) => return (200, file["content"].as_str().unwrap_or_default().to_string()),
                    None => None,
                }
            }
            (_, ["repos", owner, name, rest @ ..]) => self.repo(method, &format!("{owner}/{name}"), rest, &body),
            _ => None,
        };
        match answer {
            Some(Value::Array(_)) if !first_page => (200, "[]".into()),
            Some(answer) => (200, answer.to_string()),
            None => (404, json!({ "message": "Not Found" }).to_string()),
        }
    }

    /// Answers the REST calls under /repos/{repo}.
    fn repo(&mut self, method: &str, repo: &str, rest: &[&str], body: &Value) -> Option<Value> {
        let now = (self.ago)(0);
        let Demo { prs, ids, .. } = self;
        let mut next = || {
            *ids += 1;
            *ids
        };
        let text = body["body"].as_str().unwrap_or_default();
        // A comment by its own address: on a line, or in the conversation.
        if let (method, [kind @ ("pulls" | "issues"), "comments", id]) = (method, rest) {
            let list = if *kind == "pulls" { "comments" } else { "said" };
            let comment = prs.iter_mut().filter(|pr| pr["repo"] == repo).flat_map(|pr| pr[list].as_array_mut().into_iter().flatten()).find(|c| is(&c["id"], id))?;
            if method == "PATCH" {
                comment["body"] = json!(text);
            }
            return Some(comment.clone());
        }
        let [kind, number, rest @ ..] = rest else { return None };
        let pr = prs.iter_mut().find(|pr| pr["repo"] == repo && is(&pr["number"], number))?;
        let number = pr["number"].as_u64()?;
        match (method, *kind, rest) {
            ("GET", "pulls", []) => {}
            ("PATCH", "pulls", []) => {
                for field in ["title", "body"] {
                    if let Some(new) = body[field].as_str() {
                        pr[field] = json!(new);
                    }
                }
            }
            ("GET", "pulls", ["files"]) => {
                let listed = |file: &Value| Value::Object(file.as_object().into_iter().flatten().filter(|(field, _)| *field != "content").map(|(field, value)| (field.clone(), value.clone())).collect());
                return Some(pr["files"].as_array()?.iter().map(listed).collect());
            }
            ("GET", "pulls", ["comments"]) => return Some(pr["comments"].clone()),
            ("GET", "issues", ["comments"]) => return Some(pr["said"].clone()),
            ("GET", "pulls", ["reviews"]) => return Some(pr["reviews"].clone()),
            ("POST", "pulls", ["reviews"]) => {
                let review = next();
                let state = match body["event"].as_str() {
                    Some("APPROVE") => "APPROVED",
                    Some("REQUEST_CHANGES") => "CHANGES_REQUESTED",
                    _ => "COMMENTED",
                };
                pr["reviews"].as_array_mut()?.push(json!({ "id": review, "user": user(ME), "state": state, "submitted_at": now, "html_url": "", "body": text }));
                for c in body["comments"].as_array().into_iter().flatten() {
                    let id = next();
                    pr["comments"].as_array_mut()?.push(json!({ "id": id, "path": c["path"], "line": c["line"], "side": c["side"], "in_reply_to_id": null, "created_at": now,
                        "user": user(ME), "body": c["body"], "pull_request_review_id": review, "html_url": "" }));
                    pr["threads"].as_array_mut()?.push(thread(id, false));
                }
                if state != "COMMENTED" {
                    let opinions = pr["opinions"].as_array_mut()?;
                    opinions.retain(|o| o["author"]["login"] != ME);
                    opinions.push(opinion(ME, state));
                    let blocked = opinions.iter().any(|o| o["state"] == "CHANGES_REQUESTED");
                    pr["decision"] = json!(if blocked { "CHANGES_REQUESTED" } else { "APPROVED" });
                    pr["requests"].as_array_mut()?.retain(|r| r["requestedReviewer"]["login"] != ME);
                }
            }
            ("PUT", "pulls", ["reviews", id]) => pr["reviews"].as_array_mut()?.iter_mut().find(|r| is(&r["id"], id))?["body"] = json!(text),
            ("POST", "pulls", ["comments", id, "replies"]) => {
                let first = pr["comments"].as_array()?.iter().find(|c| is(&c["id"], id))?.clone();
                let review = next();
                pr["reviews"].as_array_mut()?.push(json!({ "id": review, "user": user(ME), "state": "COMMENTED", "submitted_at": now, "html_url": "", "body": "" }));
                pr["comments"].as_array_mut()?.push(json!({ "id": next(), "path": first["path"], "line": first["line"], "side": first["side"], "in_reply_to_id": first["id"],
                    "created_at": now, "user": user(ME), "body": text, "pull_request_review_id": review, "html_url": "" }));
            }
            ("POST" | "DELETE", "pulls", ["requested_reviewers"]) => {
                let people = body["reviewers"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string);
                let teams = body["team_reviewers"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|slug| format!("{ORG}/{slug}"));
                for name in people.chain(teams) {
                    let who = actor(&name);
                    pr["requests"].as_array_mut()?.retain(|r| r["requestedReviewer"] != who);
                    if method == "POST" {
                        pr["requests"].as_array_mut()?.push(request(&name, false));
                    }
                    let kind = if method == "POST" { "ReviewRequestedEvent" } else { "ReviewRequestRemovedEvent" };
                    pr["events"].as_array_mut()?.push(event(kind, ME, now.clone(), json!({ "requestedReviewer": who })));
                }
            }
            _ => return None,
        }
        if method != "GET" {
            pr["updated"] = json!(now);
        }
        Some(json!({ "title": pr["title"], "user": user(pr["author"].as_str()?), "body": pr["body"], "created_at": pr["created"], "html_url": html_url(repo, number),
                     "head": { "sha": sha(pr), "ref": pr["branch"] }, "base": { "ref": "main" } }))
    }

    /// Answers a GraphQL query or mutation.
    fn graphql(&mut self, query: &str) -> Value {
        if query.starts_with("mutation") {
            return self.mutate(query);
        }
        let mut data = Map::new();
        // Each search, by its alias.
        let mut searches = query.split("search(type: ISSUE, first: 100, query: ");
        let mut alias = last_word(searches.next().unwrap_or_default());
        for search in searches {
            let wanted = search.split(") {").next().unwrap_or_default();
            let found = self.prs.iter().filter(|pr| matches(pr, wanted)).map(|pr| {
                let number = pr["number"].as_u64().unwrap_or_default();
                json!({ "number": number, "title": pr["title"], "url": html_url(pr["repo"].as_str().unwrap_or_default(), number), "updatedAt": pr["updated"],
                        "viewerSubscription": pr["subscription"], "repository": { "nameWithOwner": pr["repo"] } })
            });
            data.insert(alias.trim_end_matches(':').to_string(), json!({ "nodes": found.collect::<Vec<_>>() }));
            alias = last_word(search);
        }
        if let Some(word) = quoted(query, "assignableUsers(first: 15, query: \"") {
            let fits = |(id, name): &&(&str, &str)| format!("{id} {name}").to_lowercase().contains(&word.to_lowercase());
            let people: Vec<Value> = PEOPLE.iter().filter(fits).map(|(login, name)| json!({ "login": login, "name": name })).collect();
            let teams: Vec<Value> = TEAMS.iter().filter(fits).map(|(slug, name)| json!({ "combinedSlug": slug, "name": name })).collect();
            return json!({ "data": { "repository": { "assignableUsers": { "nodes": people } }, "organization": { "teams": { "nodes": teams } } } });
        }
        // Each repository asked about, by its alias: everything we know of the PR asked for, its CODEOWNERS,
        // and who opened the issue asked for.
        let mut asked = query.split("repository(");
        let mut alias = last_word(asked.next().unwrap_or_default());
        for about in asked {
            let repo = format!("{}/{}", quoted(about, "owner: \"").unwrap_or_default(), quoted(about, "name: \"").unwrap_or_default());
            let number = about.split("(number: ").nth(1).and_then(|rest| rest.split(')').next()?.parse::<u64>().ok());
            let pr = self.prs.iter().find(|pr| pr["repo"] == repo.as_str() && pr["number"].as_u64() == number);
            let known = self.prs.iter().any(|pr| pr["repo"] == repo.as_str());
            let field = if alias.ends_with(':') { alias.trim_end_matches(':') } else { "repository" };
            data.insert(field.to_string(), json!({
                "viewerDefaultMergeMethod": "SQUASH",
                "pullRequest": pr.map(asked_pr),
                "issue": { "author": actor("erin") },
                "c0": if known { json!({ "text": CODEOWNERS }) } else { Value::Null },
            }));
            alias = last_word(about);
        }
        json!({ "data": data })
    }

    /// Makes the change a mutation asks for.
    fn mutate(&mut self, query: &str) -> Value {
        let now = (self.ago)(0);
        let id = quoted(query, "Id: \"").unwrap_or_default();
        if query.contains("resolveReviewThread") {
            let threads = self.prs.iter_mut().flat_map(|pr| pr["threads"].as_array_mut().into_iter().flatten());
            if let Some(thread) = threads.into_iter().find(|thread| thread["id"] == id) {
                thread["isResolved"] = json!(!query.contains("unresolveReviewThread"));
            }
            return json!({ "data": {} });
        }
        let Some(pr) = self.prs.iter_mut().find(|pr| node(pr) == id) else { return json!({ "errors": [{ "message": "Could not resolve to a node" }] }) };
        let mutation = query.trim_start_matches("mutation {").trim().split('(').next().unwrap_or_default();
        let happened = match mutation {
            "updateSubscription" => {
                let state = query.split("state: ").nth(1).and_then(|rest| rest.split('}').next()).unwrap_or_default().trim();
                pr["subscription"] = json!(state);
                return json!({ "data": { "updateSubscription": { "subscribable": { "viewerSubscription": state } } } });
            }
            "markPullRequestReadyForReview" => {
                pr["draft"] = json!(false);
                Some(("ReadyForReviewEvent", json!({})))
            }
            "convertPullRequestToDraft" => {
                pr["draft"] = json!(true);
                Some(("ConvertToDraftEvent", json!({})))
            }
            "mergePullRequest" => {
                pr["state"] = json!("MERGED");
                Some(("MergedEvent", json!({ "mergeRefName": "main", "commit": { "abbreviatedOid": "0d1e2f3", "url": "" } })))
            }
            "closePullRequest" => {
                pr["state"] = json!("CLOSED");
                Some(("ClosedEvent", json!({})))
            }
            "reopenPullRequest" => {
                pr["state"] = json!("OPEN");
                Some(("ReopenedEvent", json!({})))
            }
            "enablePullRequestAutoMerge" => {
                pr["auto"] = json!(true);
                None
            }
            "enqueuePullRequest" => {
                pr["queued"] = json!(true);
                None
            }
            _ => return json!({ "errors": [{ "message": "The demo doesn't know this change" }] }),
        };
        if let (Some((kind, more)), Some(events)) = (happened, pr["events"].as_array_mut()) {
            events.push(event(kind, ME, now.clone(), more));
        }
        pr["updated"] = json!(now);
        json!({ "data": {} })
    }
}

/// Whether a number is the one an address names.
fn is(number: &Value, named: &str) -> bool {
    number.as_u64().is_some_and(|number| named.parse() == Ok(number))
}

/// The id GraphQL knows a PR by.
fn node(pr: &Value) -> String {
    format!("{}#{}", pr["repo"].as_str().unwrap_or_default(), pr["number"])
}

/// The commit a PR's branch is at.
fn sha(pr: &Value) -> String {
    format!("{}-head{}", pr["repo"].as_str().unwrap_or_default().rsplit('/').next().unwrap_or_default(), pr["number"])
}

/// Whether a GitHub search like the inbox's sections make finds `pr`. Only what those searches use is read.
fn matches(pr: &Value, search: &str) -> bool {
    let asked = |name: &str| pr["requests"].as_array().into_iter().flatten().any(|r| r["requestedReviewer"]["login"] == name);
    (!search.contains("is:open") || pr["state"] == "OPEN")
        && (!search.contains("-is:draft") || pr["draft"] == false)
        && (!search.contains("author:@me") || pr["author"] == ME)
        && (!search.contains("review-requested:@me") || asked(ME))
}

/// A PR as GraphQL answers about it: every field any of the app's queries asks for.
fn asked_pr(pr: &Value) -> Value {
    let files = pr["files"].as_array().cloned().unwrap_or_default();
    let sum = |field: &str| files.iter().filter_map(|file| file[field].as_u64()).sum::<u64>();
    json!({
        "id": node(pr), "additions": sum("additions"), "deletions": sum("deletions"), "changedFiles": files.len(), "state": pr["state"], "isDraft": pr["draft"],
        "isInMergeQueue": pr["queued"] == true, "autoMergeRequest": if pr["auto"] == true { json!({ "enabledAt": "" }) } else { Value::Null },
        "reviewDecision": pr["decision"], "headRefOid": sha(pr), "author": actor(pr["author"].as_str().unwrap_or_default()),
        "files": { "nodes": files.iter().map(|file| json!({ "path": file["filename"], "additions": file["additions"], "deletions": file["deletions"] })).collect::<Vec<_>>() },
        "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "state": pr["ci"] } } }] },
        "reviewRequests": { "nodes": pr["requests"] }, "latestOpinionatedReviews": { "nodes": pr["opinions"] },
        "viewerSubscription": pr["subscription"], "mergeable": "MERGEABLE", "isMergeQueueEnabled": false, "mergeStateStatus": "CLEAN",
        "reviewThreads": { "nodes": pr["threads"] }, "timelineItems": { "nodes": pr["events"] },
    })
}

/// The last word of `text`: the alias of what a query asks for next.
fn last_word(text: &str) -> &str {
    text.split_whitespace().last().unwrap_or_default()
}

/// What's between `start` and the next double quote.
fn quoted<'t>(text: &'t str, start: &str) -> Option<&'t str> {
    text.split_once(start)?.1.split('"').next()
}

const GREET_BODY: &str = "## Why

People kept asking for it in #3, and the French office forked us to get it.

## What

- Reads the language from `LANG`, like every other command line tool.
- Knows German, Spanish, French and Italian. **English** is what you get for anything else.
- [x] unit tests
- [ ] `LC_ALL` and `LANGUAGE`, *later*

```sh
$ LANG=fr_CA.UTF-8 greeter Ada
Bonjour, Ada!
```

> No new dependencies.

| Language | Greeting |
|---|---|
| `de` | Hallo |
| `es` | Hola |
| `fr` | Bonjour |
| `it` | Ciao |";

const MAIN_RS: &str = r#" //! Says hello to whoever you name.

 use std::env;
 use std::process::ExitCode;

+mod lang;
+
 const USAGE: &str = "usage: greeter [name]";

 fn main() -> ExitCode {
     let args: Vec<String> = env::args().skip(1).collect();
     if args.iter().any(|arg| arg == "--help") {
         println!("{USAGE}");
         return ExitCode::SUCCESS;
     }
     if args.len() > 1 {
         eprintln!("{USAGE}");
         return ExitCode::FAILURE;
     }
     let name = args.first().map_or("world", String::as_str);
-    println!("Hello, {name}!");
+    let locale = env::var("LANG").unwrap_or_default();
+    println!("{}", greeting(&locale, name));
     ExitCode::SUCCESS
 }

+/// The greeting for `name`, in the language `locale` names.
+fn greeting(locale: &str, name: &str) -> String {
+    format!("{}, {name}!", lang::hello(locale))
+}
+
 #[cfg(test)]
 mod tests {
+    use super::*;
+
     #[test]
     fn usage_names_the_command() {
         assert!(super::USAGE.contains("greeter"));
     }
+
+    #[test]
+    fn the_greeting_ends_with_the_name() {
+        assert_eq!(greeting("es_MX", "Ada"), "Hola, Ada!");
+    }
 }
"#;

const LANG_RS: &str = r#"+//! The word for hello in each language we know.
+
+/// "Hello" in the language a locale like `fr_CA.UTF-8` names. English when we don't know it.
+pub fn hello(locale: &str) -> &'static str {
+    let code = locale.split(['_', '.']).next().unwrap_or_default();
+    match code {
+        "de" => "Hallo",
+        "es" => "Hola",
+        "fr" => "Bonjour",
+        "it" => "Ciao",
+        _ => "Hello",
+    }
+}
"#;

const LANG_TEST: &str = r#"+use std::process::Command;
+
+fn greeter(locale: &str) -> String {
+    let out = Command::new(env!("CARGO_BIN_EXE_greeter")).arg("Ada").env("LANG", locale).output().unwrap();
+    String::from_utf8(out.stdout).unwrap()
+}
+
+#[test]
+fn a_locale_picks_its_language() {
+    assert_eq!(greeter("fr_CA.UTF-8"), "Bonjour, Ada!\n");
+    assert_eq!(greeter("it_IT"), "Ciao, Ada!\n");
+}
+
+#[test]
+fn an_unknown_locale_gets_english() {
+    assert_eq!(greeter("tlh"), "Hello, Ada!\n");
+    assert_eq!(greeter(""), "Hello, Ada!\n");
+}
"#;

const GREET_CARGO: &str = r#" [package]
 name = "greeter"
-version = "0.3.1"
+version = "0.4.0"
 edition = "2021"
 description = "Says hello"
 license = "MIT"
"#;

const GREET_README: &str = r#" # greeter

 Says hello to whoever you name.

 ```sh
 $ greeter Ada
 Hello, Ada!
 ```

+It greets in the language your `LANG` names, when it knows it:
+
+```sh
+$ LANG=de_DE.UTF-8 greeter Ada
+Hallo, Ada!
+```
+
 ## Install

 ```sh
 cargo install greeter
 ```

 ## Licence

 MIT
"#;

const LOOKUP_RS: &str = r#" //! Finds someone's full name in the directory.

 use std::thread::sleep;
 use std::time::Duration;

 use crate::directory::{self, Timeout};

+const TRIES: u32 = 3;
+
 /// The full name for `login`, or the login itself when the directory doesn't know it.
 pub fn full_name(login: &str) -> Result<String, Timeout> {
-    let found = directory::find(login)?;
-    Ok(found.unwrap_or_else(|| login.to_string()))
+    let mut wait = Duration::from_millis(100);
+    for attempt in 1..=TRIES {
+        match directory::find(login) {
+            Ok(found) => return Ok(found.unwrap_or_else(|| login.to_string())),
+            Err(Timeout) if attempt < TRIES => sleep(wait),
+            Err(timeout) => return Err(timeout),
+        }
+        wait *= 2;
+    }
+    unreachable!("the last try returns")
 }

 #[cfg(test)]
 mod tests {
     use super::*;

     #[test]
     fn an_unknown_login_is_its_own_name() {
         assert_eq!(full_name("nobody").unwrap(), "nobody");
     }
 }
"#;

const SITE_HTML: &str = r#" <!doctype html>
 <html lang="en">
 <head>
   <meta charset="utf-8">
+  <meta name="color-scheme" content="light dark">
   <title>greeter</title>
   <link rel="stylesheet" href="style.css">
 </head>
 <body>
   <h1>greeter</h1>
   <p>Says hello to whoever you name.</p>
 </body>
 </html>
"#;

const SITE_CSS: &str = r#" :root {
   --background: #ffffff;
   --text: #1b1f24;
 }

+@media (prefers-color-scheme: dark) {
+  :root {
+    --background: #111417;
+    --text: #e6e8eb;
+  }
+}
+
 body {
   margin: 4rem auto;
   max-width: 40rem;
-  background: white;
-  color: black;
+  background: var(--background);
+  color: var(--text);
   font-family: system-ui, sans-serif;
 }
"#;

const CONFIG_RS: &str = r#"+//! The team's own greeting, from `greeter.toml` in the working directory.
+
+use std::fs;
+
+/// The greeting the config file sets, if there's a file and it sets one.
+pub fn greeting() -> Option<String> {
+    let text = fs::read_to_string("greeter.toml").unwrap_or_default();
+    text.lines().find_map(|line| {
+        let (key, value) = line.split_once('=')?;
+        (key.trim() == "greeting").then(|| value.trim().trim_matches('"').to_string())
+    })
+}
"#;

const FOOTER_HTML: &str = r#" <footer>
   <a href="/">Home</a>
-  <a href="/docs/howto.html">Docs</a>
+  <a href="/docs/usage.html">Docs</a>
   <a href="https://example.com/greeter">Source</a>
 </footer>
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{diff, github};

    fn demo() -> Demo {
        Demo::new(|minutes| format!("2026-01-01T00:00:00Z-{minutes}"))
    }

    fn get(demo: &mut Demo, path: &str) -> String {
        let (status, text) = demo.answer("GET", &format!("{API}/{path}"), None);
        assert_eq!(status, 200, "{path}");
        text
    }

    fn graphql(demo: &mut Demo, query: &str) -> String {
        demo.answer("POST", &format!("{API}/graphql"), Some(&json!({ "query": query }).to_string())).1
    }

    fn pr(demo: &mut Demo, repo: &str, number: u64) -> crate::model::Pr {
        let base = format!("repos/{repo}/pulls/{number}");
        let pages = |demo: &mut Demo, path: String| vec![get(demo, &format!("{path}?per_page=100&page=1"))];
        let (info, files, comments) = (get(demo, &base), pages(demo, format!("{base}/files")), pages(demo, format!("{base}/comments")));
        let (said, reviews) = (pages(demo, format!("repos/{repo}/issues/{number}/comments")), pages(demo, format!("{base}/reviews")));
        let owner = github::Owner { rules: &[], login: ME, teams: &[] };
        github::pr(&format!("{repo}#{number}"), &info, &files, &comments, &said, &reviews, &owner).unwrap()
    }

    #[test]
    fn a_patch_has_three_lines_around_each_change() {
        let made = file("a", " 1\n 2\n 3\n 4\n-5\n+five\n 6\n 7\n 8\n 9\n");
        assert_eq!(made["patch"], "@@ -2,7 +2,7 @@\n 2\n 3\n 4\n-5\n+five\n 6\n 7\n 8");
        assert_eq!((made["status"].as_str(), made["additions"].as_u64(), made["deletions"].as_u64()), (Some("modified"), Some(1), Some(1)));
        assert_eq!(made["content"], "1\n2\n3\n4\nfive\n6\n7\n8\n9");
        assert_eq!(file("b", "+new\n")["patch"], "@@ -0,0 +1,1 @@\n+new");
    }

    #[test]
    fn every_patch_fits_the_file_it_changes() {
        let demo = demo();
        for file in demo.prs.iter().flat_map(|pr| pr["files"].as_array().unwrap()).filter(|file| file["patch"].is_string()) {
            let content: Vec<&str> = file["content"].as_str().unwrap().lines().collect();
            for line in diff::parse(file["patch"].as_str().unwrap()).iter().flat_map(|hunk| &hunk.lines) {
                if let Some(new) = line.new {
                    assert_eq!(content[new as usize - 1], line.text, "{} line {new}", file["filename"]);
                }
            }
        }
    }

    #[test]
    fn the_inbox_reads_what_the_demo_answers() {
        let mut demo = demo();
        assert_eq!(github::login(&get(&mut demo, "user")).unwrap(), ME);
        assert_eq!(github::notifications(&get(&mut demo, "notifications?per_page=50&page=1")).unwrap().len(), 4);
        assert_eq!(get(&mut demo, "notifications?per_page=50&page=2"), "[]");
        let searches = [(0, "is:pr is:open -is:draft user-review-requested:@me"), (1, "is:pr is:open author:@me")];
        let found = github::found(&graphql(&mut demo, &github::search_query(&searches)), &[0, 1]).unwrap();
        let keys: Vec<String> = found.iter().map(|n| format!("{}:{}#{}", n.section.unwrap(), n.repo, n.pr.unwrap())).collect();
        assert_eq!(keys, ["0:modeline-demo/greeter#12", "0:modeline-demo/greeter#15", "0:modeline-demo/site#4", "1:modeline-demo/greeter#9", "1:modeline-demo/site#7"]);
        let (prs, repos) = (vec![(GREETER.to_string(), 12), (SITE.to_string(), 7)], vec![GREETER.to_string()]);
        let (summaries, codeowners) = github::summaries(&graphql(&mut demo, &github::summary_query(&prs, &repos)), &prs, &repos).unwrap();
        assert_eq!(summaries.iter().map(|(key, s)| (key.as_str(), s.files, s.draft)).collect::<Vec<_>>(), [("modeline-demo/greeter#12", 6, false), ("modeline-demo/site#7", 1, true)]);
        assert_eq!(codeowners, [(GREETER.to_string(), CODEOWNERS.to_string())]);
    }

    #[test]
    fn a_pr_reads_what_the_demo_answers() {
        let mut demo = demo();
        let greet = pr(&mut demo, GREETER, 12);
        assert_eq!((greet.files.len(), greet.threads.len(), greet.threads[1].comments.len()), (6, 2, 2));
        let timeline = graphql(&mut demo, &github::timeline_query(GREETER, "12"));
        assert_eq!(github::events(&timeline).unwrap().len(), 6);
        assert_eq!(github::resolved(&timeline), [(101, "T101".to_string(), true), (103, "T103".to_string(), false)]);
        assert_eq!(github::status(&timeline).unwrap().state, "OPEN");
        let contents = get(&mut demo, &format!("repos/{GREETER}/contents/src/main.rs?ref={}", greet.head));
        assert!(contents.contains("mod lang;"), "the file as the PR leaves it");
    }

    #[test]
    fn what_you_write_shows_when_asked_again() {
        let mut demo = demo();
        let base = format!("{API}/repos/{GREETER}/pulls/12");
        let review = json!({ "event": "APPROVE", "body": "Ship it", "comments": [{ "path": "src/lang.rs", "line": 7, "side": "RIGHT", "body": "Nice" }] }).to_string();
        assert_eq!(demo.answer("POST", &format!("{base}/reviews"), Some(&review)).0, 200);
        assert_eq!(demo.answer("POST", &format!("{base}/comments/103/replies"), Some(r#"{"body":"Me too"}"#)).0, 200);
        assert_eq!(demo.answer("PATCH", &base, Some(r#"{"title":"Greet in any language"}"#)).0, 200);
        assert_eq!(demo.answer("PATCH", &format!("{API}/repos/{GREETER}/pulls/comments/103"), Some(r#"{"body":"Reworded"}"#)).0, 200);
        let greet = pr(&mut demo, GREETER, 12);
        assert_eq!(greet.title, "Greet in any language");
        assert_eq!(greet.threads.iter().map(|t| t.comments.len()).collect::<Vec<_>>(), [2, 3, 1]);
        assert_eq!(greet.threads[1].comments[0].body, "Reworded");
        assert!(greet.conversation.iter().any(|c| c.author == "you · approved" && c.body == "Ship it"));
        // Having reviewed it, you're no longer asked to.
        let search = graphql(&mut demo, &github::search_query(&[(0, "is:open review-requested:@me")]));
        assert!(!github::found(&search, &[0]).unwrap().iter().any(|n| n.pr == Some(12)));

        let lookup = demo.answer("POST", &format!("{API}/graphql"), Some(&github::change_lookup("modeline-demo/site#7"))).1;
        let ready = github::change_body(&lookup, crate::model::Transition::Ready).unwrap();
        assert_eq!(github::changed(&demo.answer("POST", &format!("{API}/graphql"), Some(&ready)).1), Ok(()));
        let timeline = graphql(&mut demo, &github::timeline_query(SITE, "7"));
        assert!(!github::status(&timeline).unwrap().draft);
        let resolve = github::resolve_body("T103", true);
        demo.answer("POST", &format!("{API}/graphql"), Some(&resolve));
        assert!(github::resolved(&graphql(&mut demo, &github::timeline_query(GREETER, "12"))).contains(&(103, "T103".to_string(), true)));
        assert_eq!(demo.answer("DELETE", &format!("{API}/notifications/threads/n1"), None).0, 205);
        assert_eq!(github::notifications(&get(&mut demo, "notifications?per_page=50&page=1")).unwrap().len(), 3);
    }

    #[test]
    fn a_made_up_login_gets_a_drawn_picture() {
        assert!(picture(&avatar_of("alice")).starts_with("data:image/svg+xml,"));
        assert_eq!(picture("https://example.com/a.png"), "https://example.com/a.png");
    }
}
