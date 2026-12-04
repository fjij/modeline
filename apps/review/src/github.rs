//! GitHub's JSON in and out. Pure: the shell does the fetching.

use serde::Deserialize;
use serde_json::{json, Value};

use crate::diff::{self, Side};
use crate::model::{pr_key, Author, Change, Comment, Decision, File, Event, Notification, Opinion, Pr, Request, Review, Status, Subscription, Summary, Thread, Transition, Written};
use crate::owners::{self, Rule};

pub const API: &str = "https://api.github.com";

#[derive(Deserialize)]
struct RawNotification {
    id: String,
    reason: String,
    unread: bool,
    updated_at: String,
    subject: RawSubject,
    repository: RawRepo,
}

#[derive(Deserialize)]
struct RawSubject {
    title: String,
    url: Option<String>,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct RawRepo {
    full_name: String,
    html_url: String,
}

pub fn notifications(json: &str) -> Result<Vec<Notification>, String> {
    let raw: Vec<RawNotification> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(raw
        .into_iter()
        .map(|n| {
            let number: Option<u64> = n.subject.url.as_deref().and_then(|url| url.rsplit('/').next()?.parse().ok());
            let pr = number.filter(|_| n.subject.kind == "PullRequest");
            let issue = number.filter(|_| n.subject.kind == "Issue");
            let url = match (pr, issue) {
                (Some(number), _) => format!("{}/pull/{number}", n.repository.html_url),
                (_, Some(number)) => format!("{}/issues/{number}", n.repository.html_url),
                _ => n.repository.html_url,
            };
            Notification {
                section: None,
                id: n.id,
                reason: n.reason,
                unread: n.unread,
                updated_at: n.updated_at,
                title: n.subject.title,
                repo: n.repository.full_name,
                pr,
                issue,
                url,
            }
        })
        .collect())
}

pub fn login(json: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    v["login"].as_str().map(str::to_string).ok_or("no login".into())
}

/// "org/slug" for each team in a /user/teams response.
pub fn teams(json: &str) -> Vec<String> {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    let teams = v.as_array().cloned().unwrap_or_default();
    teams.iter().filter_map(|t| Some(format!("{}/{}", t["organization"]["login"].as_str()?, t["slug"].as_str()?))).collect()
}

/// One GraphQL query for the stats of `prs` and the CODEOWNERS of `repos`, aliased by index.
pub fn summary_query(prs: &[(String, u64)], repos: &[String]) -> String {
    let repo_args = |repo: &str| {
        let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
        format!("owner: {owner:?}, name: {name:?}")
    };
    let mut q = String::from("query {");
    for (i, (repo, number)) in prs.iter().enumerate() {
        q += &format!(
            " p{i}: repository({}) {{ pullRequest(number: {number}) {{ id additions deletions changedFiles state isDraft isInMergeQueue autoMergeRequest {{ enabledAt }} \
             reviewDecision headRefOid author {{ login avatarUrl(size: 64) }} files(first: 100) {{ nodes {{ path additions deletions }} }} \
             commits(last: 1) {{ nodes {{ commit {{ statusCheckRollup {{ state }} }} }} }} \
             reviewRequests(first: 50) {{ nodes {{ asCodeOwner requestedReviewer {{ ... on User {{ login avatarUrl(size: 64) }} ... on Team {{ combinedSlug avatarUrl(size: 64) }} }} }} }} \
             latestOpinionatedReviews(first: 50) {{ nodes {{ state author {{ login avatarUrl(size: 64) }} onBehalfOf(first: 10) {{ nodes {{ combinedSlug }} }} }} }} }} }}",
            repo_args(repo)
        );
    }
    for (i, repo) in repos.iter().enumerate() {
        q += &format!(" r{i}: repository({}) {{", repo_args(repo));
        for (j, path) in CODEOWNERS_PATHS.iter().enumerate() {
            q += &format!(" c{j}: object(expression: \"HEAD:{path}\") {{ ... on Blob {{ text }} }}");
        }
        q += " }";
    }
    q + " }"
}

/// One GraphQL query for people who can review in `repo`, and teams in its org, whose login or name matches `word`.
pub fn people_query(repo: &str, word: &str) -> String {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    format!(
        "query {{ repository(owner: {owner:?}, name: {name:?}) {{ assignableUsers(first: 15, query: {word:?}) {{ nodes {{ login name }} }} }} \
         organization(login: {owner:?}) {{ teams(first: 15, query: {word:?}) {{ nodes {{ combinedSlug name }} }} }} }}"
    )
}

/// (login or "org/slug", name) pairs from `people_query`'s response, people first. A user's repo has no org,
/// and a token without read:org sees no teams; those parts are just missing.
pub fn people(json: &str) -> Vec<(String, String)> {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    let pair = |n: &Value, id: &str| Some((n[id].as_str()?.to_string(), n["name"].as_str().unwrap_or_default().to_string()));
    let users = nodes(&v["data"]["repository"]["assignableUsers"]).filter_map(|n| pair(n, "login"));
    let teams = nodes(&v["data"]["organization"]["teams"]).filter_map(|n| pair(n, "combinedSlug"));
    users.chain(teams).collect()
}

/// The query for the last 100 things on PR `number`'s timeline that aren't comments or reviews, and whether
/// you're subscribed to it.
pub fn timeline_query(repo: &str, number: &str) -> String {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    let actor = "createdAt actor { login avatarUrl(size: 64) }";
    let person = "... on User { login avatarUrl(size: 64) }";
    // Reviewers can be teams; assignees can't.
    let who = "... on User { login avatarUrl(size: 64) } ... on Team { combinedSlug avatarUrl(size: 64) }";
    let reference = "number title url repository { nameWithOwner }";
    format!(
        "query {{ repository(owner: {owner:?}, name: {name:?}) {{ pullRequest(number: {number}) {{ viewerSubscription state isDraft isInMergeQueue mergeable autoMergeRequest {{ enabledAt }} \
         reviewThreads(first: 100) {{ nodes {{ id isResolved comments(first: 1) {{ nodes {{ databaseId }} }} }} }} timelineItems(last: 100, itemTypes: [\
         PULL_REQUEST_COMMIT, HEAD_REF_FORCE_PUSHED_EVENT, REVIEW_REQUESTED_EVENT, REVIEW_REQUEST_REMOVED_EVENT, LABELED_EVENT, \
         UNLABELED_EVENT, RENAMED_TITLE_EVENT, READY_FOR_REVIEW_EVENT, CONVERT_TO_DRAFT_EVENT, MERGED_EVENT, CLOSED_EVENT, \
         REOPENED_EVENT, ASSIGNED_EVENT, UNASSIGNED_EVENT, CROSS_REFERENCED_EVENT, BASE_REF_CHANGED_EVENT, HEAD_REF_DELETED_EVENT]) {{ \
         nodes {{ __typename \
         ... on PullRequestCommit {{ commit {{ oid url messageHeadline committedDate author {{ name user {{ login avatarUrl(size: 64) }} }} }} }} \
         ... on HeadRefForcePushedEvent {{ {actor} beforeCommit {{ abbreviatedOid }} afterCommit {{ abbreviatedOid url }} }} \
         ... on ReviewRequestedEvent {{ {actor} requestedReviewer {{ {who} }} }} \
         ... on ReviewRequestRemovedEvent {{ {actor} requestedReviewer {{ {who} }} }} \
         ... on LabeledEvent {{ {actor} label {{ name }} }} ... on UnlabeledEvent {{ {actor} label {{ name }} }} \
         ... on RenamedTitleEvent {{ {actor} previousTitle currentTitle }} \
         ... on ReadyForReviewEvent {{ {actor} }} ... on ConvertToDraftEvent {{ {actor} }} \
         ... on MergedEvent {{ {actor} mergeRefName commit {{ abbreviatedOid url }} }} \
         ... on ClosedEvent {{ {actor} }} ... on ReopenedEvent {{ {actor} }} ... on HeadRefDeletedEvent {{ {actor} }} \
         ... on AssignedEvent {{ {actor} assignee {{ {person} }} }} ... on UnassignedEvent {{ {actor} assignee {{ {person} }} }} \
         ... on CrossReferencedEvent {{ {actor} source {{ ... on PullRequest {{ {reference} }} ... on Issue {{ {reference} }} }} }} \
         ... on BaseRefChangedEvent {{ {actor} previousRefName currentRefName }} }} }} }} }} }}"
    )
}

/// The events in `timeline_query`'s response.
pub fn events(json: &str) -> Result<Vec<Event>, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if let Some(message) = v["errors"][0]["message"].as_str() {
        return Err(message.to_string());
    }
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let who = |v: &Value| (!v.is_null()).then(|| (s(&v["login"]) + &s(&v["combinedSlug"]), s(&v["avatarUrl"])));
    let event = |n: &Value| -> Option<Event> {
        let kind = n["__typename"].as_str()?;
        let mut e = Event {
            actor: n["actor"]["login"].as_str().unwrap_or("ghost").to_string(),
            avatar: s(&n["actor"]["avatarUrl"]),
            action: String::new(),
            subject: None,
            detail: String::new(),
            at: s(&n["createdAt"]),
            url: s(&n["commit"]["url"]) + &s(&n["afterCommit"]["url"]) + &s(&n["source"]["url"]),
        };
        let quoted = |a: &Value, b: &Value| format!("“{}” to “{}”", s(a), s(b));
        let (action, detail) = match kind {
            "PullRequestCommit" => {
                let c = &n["commit"];
                let user = &c["author"]["user"];
                e.actor = user["login"].as_str().map_or_else(|| s(&c["author"]["name"]), str::to_string);
                e.avatar = s(&user["avatarUrl"]);
                e.at = s(&c["committedDate"]);
                let oid: String = s(&c["oid"]).chars().take(7).collect();
                ("committed", format!("{oid} {}", s(&c["messageHeadline"])))
            }
            "HeadRefForcePushedEvent" => {
                ("force-pushed", format!("{} → {}", s(&n["beforeCommit"]["abbreviatedOid"]), s(&n["afterCommit"]["abbreviatedOid"])))
            }
            "ReviewRequestedEvent" | "ReviewRequestRemovedEvent" => {
                e.subject = who(&n["requestedReviewer"]);
                let action = if kind == "ReviewRequestedEvent" { "requested a review from" } else { "took back the review request for" };
                (action, String::new())
            }
            "AssignedEvent" | "UnassignedEvent" => {
                e.subject = who(&n["assignee"]);
                (if kind == "AssignedEvent" { "assigned" } else { "unassigned" }, String::new())
            }
            "LabeledEvent" => ("added the label", s(&n["label"]["name"])),
            "UnlabeledEvent" => ("removed the label", s(&n["label"]["name"])),
            "RenamedTitleEvent" => ("renamed this from", quoted(&n["previousTitle"], &n["currentTitle"])),
            "ReadyForReviewEvent" => ("marked this ready for review", String::new()),
            "ConvertToDraftEvent" => ("marked this as a draft", String::new()),
            "MergedEvent" => ("merged", format!("{} into {}", s(&n["commit"]["abbreviatedOid"]), s(&n["mergeRefName"]))),
            "ClosedEvent" => ("closed this", String::new()),
            "ReopenedEvent" => ("reopened this", String::new()),
            "HeadRefDeletedEvent" => ("deleted the branch", String::new()),
            "CrossReferencedEvent" => {
                let r = &n["source"];
                ("mentioned this in", format!("{}#{} {}", s(&r["repository"]["nameWithOwner"]), r["number"], s(&r["title"])))
            }
            "BaseRefChangedEvent" => ("changed the base branch from", format!("{} to {}", s(&n["previousRefName"]), s(&n["currentRefName"]))),
            _ => return None,
        };
        e.action = action.to_string();
        e.detail = detail;
        Some(e)
    };
    Ok(nodes(&v["data"]["repository"]["pullRequest"]["timelineItems"]).filter_map(event).collect())
}

/// Where the PR stands, from `timeline_query`'s response.
pub fn status(json: &str) -> Option<Status> {
    let v: Value = serde_json::from_str(json).ok()?;
    let pr = &v["data"]["repository"]["pullRequest"];
    Some(Status {
        state: pr["state"].as_str()?.to_string(),
        draft: pr["isDraft"].as_bool().unwrap_or(false),
        queued: pr["isInMergeQueue"].as_bool().unwrap_or(false),
        auto_merge: !pr["autoMergeRequest"].is_null(),
        conflicts: pr["mergeable"].as_str() == Some("CONFLICTING"),
    })
}

/// Each review thread from `timeline_query`'s response: its first comment's id, its own id, and whether
/// it's resolved.
pub fn resolved(json: &str) -> Vec<(u64, String, bool)> {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    let thread = |t: &Value| Some((t["comments"]["nodes"][0]["databaseId"].as_u64()?, t["id"].as_str()?.to_string(), t["isResolved"].as_bool()?));
    nodes(&v["data"]["repository"]["pullRequest"]["reviewThreads"]).filter_map(thread).collect()
}

/// The body that resolves the thread with id `node`, or unresolves it.
pub fn resolve_body(node: &str, to: bool) -> String {
    let mutation = if to { "resolveReviewThread" } else { "unresolveReviewThread" };
    json!({ "query": format!("mutation {{ {mutation}(input: {{threadId: {node:?}}}) {{ clientMutationId }} }}") }).to_string()
}

/// Asks for what changing where PR `key` stands needs: its id, how its repo merges by default, and for a
/// merge, whether its branch has a merge queue and whether it can merge now.
pub fn change_lookup(key: &str) -> String {
    let (repo, number) = key.split_once('#').unwrap_or((key, "0"));
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    let q = format!("query {{ repository(owner: {owner:?}, name: {name:?}) {{ viewerDefaultMergeMethod pullRequest(number: {number}) {{ id isMergeQueueEnabled mergeStateStatus }} }} }}");
    json!({ "query": q }).to_string()
}

/// The ways to try merging a PR, best first, from `change_lookup`'s response: through its branch's merge queue
/// if it has one or else at once, when it can merge now; by itself once it can, when it can't yet. While
/// GitHub is still working out which, both are worth a try.
pub fn merge_ways(lookup: &str) -> Vec<Transition> {
    let v: Value = serde_json::from_str(lookup).unwrap_or_default();
    let pr = &v["data"]["repository"]["pullRequest"];
    let now = if pr["isMergeQueueEnabled"].as_bool().unwrap_or(false) { Transition::Queue } else { Transition::Merge };
    match pr["mergeStateStatus"].as_str() {
        Some("CLEAN" | "HAS_HOOKS" | "UNSTABLE") => vec![now],
        Some("BLOCKED" | "BEHIND" | "DIRTY" | "DRAFT") => vec![Transition::AutoMerge],
        _ => vec![now, Transition::AutoMerge],
    }
}

/// The body that makes the change `to`, from `change_lookup`'s response.
pub fn change_body(lookup: &str, to: Transition) -> Result<String, String> {
    let v: Value = serde_json::from_str(lookup).map_err(|e| e.to_string())?;
    let repo = &v["data"]["repository"];
    let id = repo["pullRequest"]["id"].as_str().ok_or_else(|| v["errors"][0]["message"].as_str().unwrap_or("PR not found").to_string())?;
    let method = repo["viewerDefaultMergeMethod"].as_str().unwrap_or("MERGE");
    let q = match to {
        Transition::Ready => format!("markPullRequestReadyForReview(input: {{pullRequestId: {id:?}}}) {{ clientMutationId }}"),
        Transition::Draft => format!("convertPullRequestToDraft(input: {{pullRequestId: {id:?}}}) {{ clientMutationId }}"),
        Transition::Merge => format!("mergePullRequest(input: {{pullRequestId: {id:?}, mergeMethod: {method}}}) {{ clientMutationId }}"),
        Transition::AutoMerge => format!("enablePullRequestAutoMerge(input: {{pullRequestId: {id:?}, mergeMethod: {method}}}) {{ clientMutationId }}"),
        Transition::Queue => format!("enqueuePullRequest(input: {{pullRequestId: {id:?}}}) {{ clientMutationId }}"),
        Transition::Close => format!("closePullRequest(input: {{pullRequestId: {id:?}}}) {{ clientMutationId }}"),
        Transition::Reopen => format!("reopenPullRequest(input: {{pullRequestId: {id:?}}}) {{ clientMutationId }}"),
    };
    Ok(json!({ "query": format!("mutation {{ {q} }}") }).to_string())
}

/// Whether a change went through, from its response.
pub fn changed(json: &str) -> Result<(), String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    match v["errors"][0]["message"].as_str() {
        Some(message) => Err(message.to_string()),
        None => Ok(()),
    }
}

/// Whether you get notifications for the PR, from `timeline_query`'s response: SUBSCRIBED, UNSUBSCRIBED or IGNORED.
pub fn subscription(json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(json).ok()?;
    v["data"]["repository"]["pullRequest"]["viewerSubscription"].as_str().map(str::to_string)
}

/// A GraphQL connection's nodes.
fn nodes(connection: &Value) -> impl Iterator<Item = &Value> {
    connection["nodes"].as_array().into_iter().flatten()
}

/// One GraphQL query running each search, aliased by its section's index.
pub fn search_query(searches: &[(usize, &str)]) -> String {
    let mut q = String::from("query {");
    for (i, search) in searches {
        q += &format!(
            " s{i}: search(type: ISSUE, first: 100, query: {search:?}) {{ nodes {{ ... on PullRequest {{ \
             number title url updatedAt viewerSubscription repository {{ nameWithOwner }} }} }} }}"
        );
    }
    q + " }"
}

/// The PRs `search_query` found for `sections`, as notifications tagged with the section that found them. PRs
/// you've ignored are left out.
pub fn found(json: &str, sections: &[usize]) -> Result<Vec<Notification>, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if let Some(message) = v["errors"][0]["message"].as_str() {
        return Err(message.to_string());
    }
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let mut out = Vec::new();
    for &i in sections {
        for n in nodes(&v["data"][format!("s{i}")]) {
            let (Some(number), "SUBSCRIBED" | "UNSUBSCRIBED") = (n["number"].as_u64(), n["viewerSubscription"].as_str().unwrap_or("UNSUBSCRIBED")) else {
                continue;
            };
            let repo = s(&n["repository"]["nameWithOwner"]);
            out.push(Notification {
                id: format!("search:{i}:{}", pr_key(&repo, number)),
                reason: String::new(),
                unread: false,
                updated_at: s(&n["updatedAt"]),
                title: s(&n["title"]),
                repo,
                pr: Some(number),
                issue: None,
                url: s(&n["url"]),
                section: Some(i),
            });
        }
    }
    Ok(out)
}

/// The body that sets how GitHub notifies you about a PR, by its GraphQL `node` id.
pub fn subscribe_body(node: &str, to: Subscription) -> String {
    let state = to.api();
    let q = format!("mutation {{ updateSubscription(input: {{subscribableId: {node:?}, state: {state}}}) {{ subscribable {{ viewerSubscription }} }} }}");
    json!({ "query": q }).to_string()
}

/// A GraphQL response's first error, for calls that answer 200 even when they fail.
pub fn graphql_error(json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(json).ok()?;
    v["errors"][0]["message"].as_str().map(str::to_string)
}

/// Whether `subscribe_body`'s answer set the PR `to` the state asked for. GitHub can answer without an error
/// and still leave it in another state.
pub fn subscribed(json: &str, to: Subscription) -> Result<(), String> {
    if let Some(error) = graphql_error(json) {
        return Err(error);
    }
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    match v["data"]["updateSubscription"]["subscribable"]["viewerSubscription"].as_str() {
        Some(state) if state == to.api() => Ok(()),
        Some(state) => Err(format!("GitHub set it to {state}, not {}", to.api())),
        None => Err("GitHub didn't say what it set".into()),
    }
}

/// Where GitHub looks for CODEOWNERS, in order.
const CODEOWNERS_PATHS: [&str; 3] = [".github/CODEOWNERS", "CODEOWNERS", "docs/CODEOWNERS"];

/// (pr key, summary) pairs, and (repo, CODEOWNERS text) pairs.
/// Asks who opened each of `issues` (repo and number).
pub fn issues_query(issues: &[(String, u64)]) -> String {
    let mut q = String::from("query {");
    for (i, (repo, number)) in issues.iter().enumerate() {
        let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
        q += &format!(" i{i}: repository(owner: {owner:?}, name: {name:?}) {{ issue(number: {number}) {{ author {{ login avatarUrl(size: 64) }} }} }}");
    }
    q + " }"
}

/// Reads `issues_query`'s response, by "owner/repo#number". Issues GitHub can't find are left out.
pub fn issue_authors(json: &str, issues: &[(String, u64)]) -> Vec<(String, Author)> {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    let found = issues.iter().enumerate().filter_map(|(i, (repo, number))| {
        let author = &v["data"][format!("i{i}")]["issue"]["author"];
        let login = author["login"].as_str()?.to_string();
        Some((pr_key(repo, *number), Author { login, avatar: author["avatarUrl"].as_str().unwrap_or_default().to_string() }))
    });
    found.collect()
}

type Summaries = (Vec<(String, Summary)>, Vec<(String, String)>);

/// Reads `summary_query`'s response.
pub fn summaries(json: &str, prs: &[(String, u64)], repos: &[String]) -> Result<Summaries, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let data = &v["data"];
    if data.is_null() {
        return Err(v["errors"][0]["message"].as_str().unwrap_or("GraphQL error").to_string());
    }
    let summaries = prs
        .iter()
        .enumerate()
        .filter_map(|(i, (repo, number))| {
            let p = &data[format!("p{i}")]["pullRequest"];
            let str_of = |v: &Value| v.as_str().map(str::to_string);
            let summary = Summary {
                additions: p["additions"].as_u64()?,
                deletions: p["deletions"].as_u64().unwrap_or(0),
                files: p["changedFiles"].as_u64().unwrap_or(0),
                state: str_of(&p["state"]).unwrap_or_default(),
                draft: p["isDraft"].as_bool().unwrap_or(false),
                decision: str_of(&p["reviewDecision"]),
                ci: str_of(&p["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["state"]),
                author: str_of(&p["author"]["login"]).unwrap_or_default(),
                avatar: str_of(&p["author"]["avatarUrl"]).unwrap_or_default(),
                head: str_of(&p["headRefOid"]).unwrap_or_default(),
                node: str_of(&p["id"]).unwrap_or_default(),
                queued: p["isInMergeQueue"].as_bool().unwrap_or(false),
                auto_merge: !p["autoMergeRequest"].is_null(),
                changes: p["files"]["nodes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|f| {
                        let (additions, deletions) = (f["additions"].as_u64().unwrap_or(0), f["deletions"].as_u64().unwrap_or(0));
                        Some(Change { path: str_of(&f["path"])?, additions, deletions })
                    })
                    .collect(),
                requested: nodes(&p["reviewRequests"])
                    .filter_map(|r| {
                        let who = &r["requestedReviewer"];
                        let name = str_of(&who["login"]).or_else(|| str_of(&who["combinedSlug"]))?;
                        let avatar = str_of(&who["avatarUrl"]).unwrap_or_default();
                        Some(Request { name, code_owner: r["asCodeOwner"].as_bool().unwrap_or(false), avatar })
                    })
                    .collect(),
                reviews: nodes(&p["latestOpinionatedReviews"])
                    .filter_map(|r| {
                        let approved = match r["state"].as_str()? {
                            "APPROVED" => true,
                            "CHANGES_REQUESTED" => false,
                            _ => return None,
                        };
                        let teams = nodes(&r["onBehalfOf"]).filter_map(|t| str_of(&t["combinedSlug"])).collect();
                        let avatar = str_of(&r["author"]["avatarUrl"]).unwrap_or_default();
                        Some(Opinion { login: str_of(&r["author"]["login"])?, approved, teams, avatar })
                    })
                    .collect(),
            };
            Some((pr_key(repo, *number), summary))
        })
        .collect();
    let codeowners = repos
        .iter()
        .enumerate()
        .filter_map(|(i, repo)| {
            let r = &data[format!("r{i}")];
            let text = (0..CODEOWNERS_PATHS.len()).find_map(|j| r[format!("c{j}")]["text"].as_str())?;
            Some((repo.clone(), text.to_string()))
        })
        .collect();
    Ok((summaries, codeowners))
}

#[derive(Deserialize)]
struct RawFile {
    filename: String,
    previous_filename: Option<String>,
    status: String,
    additions: u64,
    deletions: u64,
    patch: Option<String>,
    #[serde(default)]
    sha: String,
}

#[derive(Deserialize)]
struct RawComment {
    id: u64,
    path: String,
    line: Option<u32>,
    side: Option<Side>,
    in_reply_to_id: Option<u64>,
    user: Option<RawUser>,
    body: String,
    #[serde(default)]
    body_html: String,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    html_url: String,
    /// The review it was left in.
    #[serde(default)]
    pull_request_review_id: Option<u64>,
}

#[derive(Deserialize)]
struct RawUser {
    login: String,
    #[serde(default)]
    avatar_url: String,
}

/// Who's asking, to work out which files are theirs.
pub struct Owner<'a> {
    pub rules: &'a [Rule],
    pub login: &'a str,
    pub teams: &'a [String],
}

/// Builds a PR from the /pulls/{n}, /pulls/{n}/files and /pulls/{n}/comments responses (each page of a list).
/// Builds a PR from its REST responses: /pulls/{n}, and the pages of its /files, /comments (on lines),
/// /issues/{n}/comments and /reviews.
pub fn pr(
    key: &str,
    info: &str,
    files: &[String],
    comments: &[String],
    issue_comments: &[String],
    reviews: &[String],
    owner: &Owner,
) -> Result<Pr, String> {
    let info: Value = serde_json::from_str(info).map_err(|e| e.to_string())?;
    let pages = |pages: &[String]| -> Result<Vec<Value>, String> {
        let mut all = Vec::new();
        for page in pages {
            let items: Vec<Value> = serde_json::from_str(page).map_err(|e| e.to_string())?;
            all.extend(items);
        }
        Ok(all)
    };
    let mut files: Vec<File> = pages(files)?
        .into_iter()
        .filter_map(|f| serde_json::from_value::<RawFile>(f).ok())
        .map(|f| File {
            mine: owners::is_mine(owner.rules, &f.filename, owner.login, owner.teams),
            hunks: {
                let mut hunks = f.patch.as_deref().map(diff::parse).unwrap_or_default();
                crate::syntax::hunks(&f.filename, &mut hunks);
                hunks
            },
            path: f.filename,
            from: f.previous_filename,
            status: f.status,
            additions: f.additions,
            deletions: f.deletions,
            generated: false,
            lines: None,
            sha: f.sha,
        })
        .collect();
    files.sort_by(|a, b| crate::tree::order(&a.path, &b.path));
    let comments: Vec<RawComment> = pages(comments)?.into_iter().filter_map(|c| serde_json::from_value(c).ok()).collect();
    let author = info["user"]["login"].as_str().unwrap_or_default().to_string();
    let login = |v: &Value| v["user"]["login"].as_str().unwrap_or("ghost").to_string();
    // Lines end the same way everywhere, so text put back unchanged is no edit.
    let text = |v: &Value| signed(v["body"].as_str().unwrap_or_default(), v["body_html"].as_str().unwrap_or_default()).trim().replace("\r\n", "\n");
    let avatar = |v: &Value| v["user"]["avatar_url"].as_str().unwrap_or_default().to_string();
    let at = |v: &Value, field: &str| v[field].as_str().unwrap_or_default().to_string();
    let url = |v: &Value| v["html_url"].as_str().unwrap_or_default().to_string();
    let (repo, number) = key.split_once('#').unwrap_or((key, ""));
    // What editing it needs: `path` is where on the API, ending in its id.
    let written = |v: &Value, path: String| {
        // Trimmed like the text that's shown, so a line is the same line in both.
        Some(Written { path, login: login(v), raw: v["body"].as_str().unwrap_or_default().trim().replace("\r\n", "\n"), shown: text(v) })
    };
    let id = |v: &Value| v["id"].as_u64().unwrap_or_default();
    // The review each thread was raised in, by the thread's first comment.
    let raised: std::collections::HashMap<u64, u64> = comments.iter().filter(|c| c.in_reply_to_id.is_none()).filter_map(|c| Some((c.id, c.pull_request_review_id?))).collect();
    // What's said, each with the id of the review it is, if it's one.
    let mut said: Vec<(Option<u64>, Comment)> = pages(issue_comments)?
        .iter()
        .map(|c| Comment {
            author: login(c),
            decision: None,
            avatar: avatar(c),
            body: text(c),
            at: at(c, "created_at"),
            url: url(c),
            written: written(c, format!("repos/{repo}/issues/comments/{}", id(c))),
            edited: false,
            resolved: false,
        })
        .map(|comment| (None, comment))
        .collect();
    for r in pages(reviews)? {
        // A plain COMMENTED review that says nothing and raised no thread only holds replies, which show in
        // their threads.
        let (verdict, decision) = match r["state"].as_str().unwrap_or_default() {
            "APPROVED" => ("approved", Some(Decision::Approved)),
            "CHANGES_REQUESTED" => ("requested changes", Some(Decision::ChangesRequested)),
            "DISMISSED" => ("review dismissed", Some(Decision::Dismissed)),
            _ if text(&r).is_empty() && !raised.values().any(|&review| review == id(&r)) => continue,
            _ => ("reviewed", None),
        };
        let author = format!("{} · {verdict}", login(&r));
        let written = written(&r, format!("repos/{repo}/pulls/{number}/reviews/{}", id(&r)));
        said.push((Some(id(&r)), Comment { author, decision, avatar: avatar(&r), body: text(&r), at: at(&r, "submitted_at"), url: url(&r), written, edited: false, resolved: false }));
    }
    said.sort_by(|a, b| a.1.at.cmp(&b.1.at));
    let description = Comment {
        author: format!("{author} · description"),
        decision: None,
        avatar: avatar(&info),
        body: text(&info),
        at: at(&info, "created_at"),
        url: url(&info),
        written: written(&info, format!("repos/{repo}/pulls/{number}")),
        edited: false,
        resolved: false,
    };
    let description = Some(description).filter(|d| !d.body.is_empty());
    // Each thread is listed under the review that raised it, found by where that review is in the conversation.
    let first = description.iter().count();
    let mut threads = threads(comments, repo);
    for thread in &mut threads {
        let review = raised.get(&thread.id);
        thread.note = review.and_then(|review| said.iter().position(|(id, _)| id.as_ref() == Some(review))).map(|at| first + at);
    }
    let conversation = description.clone().into_iter().chain(said.into_iter().map(|(_, comment)| comment)).collect();
    Ok(Pr {
        key: key.to_string(),
        title: info["title"].as_str().unwrap_or_default().to_string(),
        titled: info["title"].as_str().unwrap_or_default().to_string(),
        author,
        head: info["head"]["sha"].as_str().unwrap_or_default().to_string(),
        from: info["head"]["ref"].as_str().unwrap_or_default().to_string(),
        into: info["base"]["ref"].as_str().unwrap_or_default().to_string(),
        url: info["html_url"].as_str().unwrap_or_default().to_string(),
        files,
        threads,
        conversation,
        events: Vec::new(),
        subscription: None,
        status: None,
        body: info["body"].as_str().unwrap_or_default().trim().replace("\r\n", "\n"),
        described: description.is_some(),
        description,
    })
}

/// `body` with its attachments' links swapped for the signed ones in `html`, GitHub's rendering of it, so
/// images from private repos load. A signed link holds its attachment's id.
fn signed(body: &str, html: &str) -> String {
    let srcs: Vec<&str> = html.split("src=\"").skip(1).filter_map(|s| s.split('"').next()).collect();
    let attachments = body.split(|c: char| c.is_whitespace() || "\"()<>".contains(c)).filter(|w| w.starts_with("https://github.com/") && w.contains("/assets/"));
    let mut out = body.to_string();
    for url in attachments {
        let id = url.rsplit('/').next().unwrap_or_default();
        if let Some(src) = srcs.iter().find(|s| !id.is_empty() && s.contains(id)) {
            out = out.replace(url, &src.replace("&amp;", "&"));
        }
    }
    out
}

/// Groups comments into threads: each reply joins the thread of the comment it answers.
fn threads(comments: Vec<RawComment>, repo: &str) -> Vec<Thread> {
    let mut threads: Vec<(u64, Thread)> = Vec::new();
    for c in comments {
        let (author, avatar) = c.user.map_or_else(|| ("ghost".into(), String::new()), |u| (u.login, u.avatar_url));
        let shown = signed(&c.body, &c.body_html).replace("\r\n", "\n");
        let written = Some(Written { path: format!("repos/{repo}/pulls/comments/{}", c.id), login: author.clone(), raw: c.body.replace("\r\n", "\n"), shown: shown.clone() });
        let comment = Comment { author, decision: None, avatar, body: shown, at: c.created_at, url: c.html_url, written, edited: false, resolved: false };
        match c.in_reply_to_id.and_then(|root| threads.iter_mut().find(|(id, _)| *id == root)) {
            Some((_, thread)) => thread.comments.push(comment),
            None => threads.push((
                c.id,
                Thread { id: c.id, node: String::new(), resolved: false, path: c.path, side: c.side.unwrap_or(Side::Right), line: c.line, comments: vec![comment], note: None },
            )),
        }
    }
    threads.into_iter().map(|(_, t)| t).collect()
}

/// The body of POST /repos/{repo}/pulls/{n}/reviews.
/// The body for adding or removing review requests: logins, and teams by slug without their org.
pub fn reviewers_body<'n>(names: impl IntoIterator<Item = &'n String>) -> String {
    let (teams, people): (Vec<&String>, Vec<&String>) = names.into_iter().partition(|n| n.contains('/'));
    let slugs: Vec<&str> = teams.iter().map(|t| t.split_once('/').map_or(t.as_str(), |(_, slug)| slug)).collect();
    json!({ "reviewers": people, "team_reviewers": slugs }).to_string()
}

pub fn review_body(review: &Review) -> String {
    let comments: Vec<Value> = review
        .drafts
        .iter()
        .map(|d| {
            let mut c = json!({ "path": d.path, "line": d.line, "side": d.side, "body": d.body });
            if let Some((side, line)) = d.start {
                c["start_line"] = json!(line);
                c["start_side"] = json!(side);
            }
            c
        })
        .collect();
    let event = review.verdict.unwrap_or(crate::model::Verdict::Comment).event();
    json!({ "commit_id": review.commit, "event": event, "body": review.body, "comments": comments }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Draft, Verdict};

    #[test]
    fn subscribing_checks_the_state_github_set() {
        let answer = |state: &str| format!(r#"{{"data":{{"updateSubscription":{{"subscribable":{{"viewerSubscription":"{state}"}}}}}}}}"#);
        assert_eq!(subscribed(&answer("IGNORED"), Subscription::Ignored), Ok(()));
        assert_eq!(subscribed(&answer("UNSUBSCRIBED"), Subscription::Ignored), Err("GitHub set it to UNSUBSCRIBED, not IGNORED".into()));
        assert!(subscribed(r#"{"errors":[{"message":"no"}]}"#, Subscription::Ignored).is_err());
    }

    #[test]
    fn attachments_get_signed_links() {
        let body = "see ![a](https://github.com/user-attachments/assets/abc-1)\n<img src=\"https://github.com/user-attachments/assets/def-2\" />\nand https://x.y";
        let html = r#"<img src="https://private-user-images.githubusercontent.com/9/1-abc-1.png?jwt=t&amp;x=1"><img src="https://p/2-def-2.png?jwt=u">"#;
        let want = "see ![a](https://private-user-images.githubusercontent.com/9/1-abc-1.png?jwt=t&x=1)\n<img src=\"https://p/2-def-2.png?jwt=u\" />\nand https://x.y";
        assert_eq!(signed(body, html), want);
        assert_eq!(signed(body, ""), body, "unchanged without HTML");
    }

    #[test]
    fn reads_notifications() {
        let json = r#"[{"id":"7","reason":"author","unread":false,"updated_at":"2026-01-01T00:00:00Z",
            "subject":{"title":"Fix","url":"https://api.github.com/repos/o/r/pulls/12","type":"PullRequest"},
            "repository":{"full_name":"o/r","html_url":"https://github.com/o/r"}},
            {"id":"8","reason":"ci_activity","unread":true,"updated_at":"2026-01-01T00:00:00Z",
            "subject":{"title":"CI","url":null,"type":"CheckSuite"},
            "repository":{"full_name":"o/r","html_url":"https://github.com/o/r"}},
            {"id":"9","reason":"mention","unread":true,"updated_at":"2026-01-01T00:00:00Z",
            "subject":{"title":"Bug","url":"https://api.github.com/repos/o/r/issues/5","type":"Issue"},
            "repository":{"full_name":"o/r","html_url":"https://github.com/o/r"}}]"#;
        let n = notifications(json).unwrap();
        assert_eq!(n[0].key().as_deref(), Some("o/r#12"));
        assert_eq!(n[0].url, "https://github.com/o/r/pull/12");
        assert_eq!((n[1].pr, n[1].issue), (None, None));
        assert_eq!((n[2].pr, n[2].issue_key().as_deref()), (None, Some("o/r#5")));
        assert_eq!(n[2].url, "https://github.com/o/r/issues/5");
    }

    #[test]
    fn changes_where_a_pr_stands() {
        assert!(change_lookup("o/r#12").contains(r#"repository(owner: \"o\", name: \"r\") { viewerDefaultMergeMethod pullRequest(number: 12)"#));
        let lookup = r#"{"data":{"repository":{"viewerDefaultMergeMethod":"SQUASH","pullRequest":{"id":"PR_1"}}}}"#;
        assert!(change_body(lookup, Transition::Merge).unwrap().contains(r#"mergePullRequest(input: {pullRequestId: \"PR_1\", mergeMethod: SQUASH})"#));
        assert!(change_body(lookup, Transition::Queue).unwrap().contains("enqueuePullRequest"));
        assert!(change_body(lookup, Transition::Close).unwrap().contains(r#"closePullRequest(input: {pullRequestId: \"PR_1\"})"#));
        let ways = |pr: &str| merge_ways(&format!(r#"{{"data":{{"repository":{{"pullRequest":{{{pr}}}}}}}}}"#));
        assert_eq!(ways(r#""isMergeQueueEnabled":true,"mergeStateStatus":"CLEAN""#), [Transition::Queue]);
        assert_eq!(ways(r#""isMergeQueueEnabled":false,"mergeStateStatus":"UNSTABLE""#), [Transition::Merge]);
        assert_eq!(ways(r#""isMergeQueueEnabled":true,"mergeStateStatus":"BLOCKED""#), [Transition::AutoMerge], "checks or reviews are still wanted");
        assert_eq!(ways(r#""isMergeQueueEnabled":false,"mergeStateStatus":"UNKNOWN""#), [Transition::Merge, Transition::AutoMerge]);
        assert!(change_body(r#"{"data":{"repository":null},"errors":[{"message":"gone"}]}"#, Transition::Ready).is_err());
        assert_eq!(changed(r#"{"errors":[{"message":"Pull request is in clean status"}]}"#), Err("Pull request is in clean status".into()));
        assert_eq!(changed(r#"{"data":{}}"#), Ok(()));
        let timeline = r#"{"data":{"repository":{"pullRequest":{"state":"OPEN","isDraft":true,"isInMergeQueue":false,"mergeable":"CONFLICTING","autoMergeRequest":{"enabledAt":"x"}}}}}"#;
        assert_eq!(status(timeline).unwrap().label(), "Draft · auto-merge on · conflicts");
    }

    #[test]
    fn reads_issue_authors() {
        let issues = [("o/r".to_string(), 5), ("o/r".to_string(), 6)];
        assert!(issues_query(&issues).contains(r#"i1: repository(owner: "o", name: "r") { issue(number: 6)"#));
        let json = r#"{"data":{"i0":{"issue":{"author":{"login":"ann","avatarUrl":"https://a/ann"}}},"i1":null}}"#;
        let want = Author { login: "ann".into(), avatar: "https://a/ann".into() };
        assert_eq!(issue_authors(json, &issues), [("o/r#5".to_string(), want)], "a missing issue is left out");
    }

    #[test]
    fn reads_summaries_and_codeowners() {
        let prs = [("o/r".to_string(), 12)];
        let repos = ["o/r".to_string()];
        assert!(summary_query(&prs, &repos).contains(r#"p0: repository(owner: "o", name: "r") { pullRequest(number: 12)"#));
        let json = r#"{"data":{"p0":{"pullRequest":{"additions":3,"deletions":1,"changedFiles":2,"state":"OPEN","isDraft":false,
            "reviewDecision":null,"author":{"login":"a","avatarUrl":"https://av/a"},"files":{"nodes":[{"path":"x.rs","additions":3,"deletions":1}]},
            "commits":{"nodes":[{"commit":{"statusCheckRollup":{"state":"SUCCESS"}}}]},
            "reviewRequests":{"nodes":[{"asCodeOwner":true,"requestedReviewer":{"combinedSlug":"o/data"}},{"asCodeOwner":false,"requestedReviewer":{"login":"b"}}]},
            "latestOpinionatedReviews":{"nodes":[{"state":"APPROVED","author":{"login":"c"},"onBehalfOf":{"nodes":[{"combinedSlug":"o/web"}]}},
              {"state":"DISMISSED","author":{"login":"d"},"onBehalfOf":{"nodes":[]}}]}}},
            "r0":{"c0":null,"c1":{"text":"* @me"},"c2":null}}}"#;
        let (s, c) = summaries(json, &prs, &repos).unwrap();
        assert_eq!(s[0].1.ci.as_deref(), Some("SUCCESS"));
        assert_eq!(s[0].1.avatar, "https://av/a");
        let requested = [Request { name: "o/data".into(), code_owner: true, avatar: String::new() }, Request { name: "b".into(), code_owner: false, avatar: String::new() }];
        assert_eq!(s[0].1.requested, requested);
        assert_eq!(s[0].1.reviews, [Opinion { login: "c".into(), approved: true, teams: vec!["o/web".into()], avatar: String::new() }]);
        assert_eq!(s[0].1.approvers(), ["c", "o/web"]);
        assert_eq!(s[0].1.changes, [Change { path: "x.rs".into(), additions: 3, deletions: 1 }]);
        assert_eq!(c, [("o/r".to_string(), "* @me".to_string())]);
    }

    #[test]
    fn replies_join_their_thread() {
        let page = r#"[{"id":1,"path":"a","line":3,"side":"RIGHT","in_reply_to_id":null,"user":{"login":"x"},"body":"?"},
            {"id":2,"path":"a","line":3,"side":"RIGHT","in_reply_to_id":1,"user":{"login":"y"},"body":"!"},
            {"id":3,"path":"b","line":null,"side":"LEFT","in_reply_to_id":null,"user":null,"body":"old"}]"#;
        let owner = Owner { rules: &[], login: "me", teams: &[] };
        let pr = pr("o/r#1", r#"{"title":"T","user":{"login":"a"},"head":{"sha":"abc"}}"#, &[], &[page.into()], &[], &[], &owner).unwrap();
        assert_eq!(pr.threads.len(), 2);
        assert_eq!(pr.threads[0].comments.len(), 2);
        assert_eq!(pr.threads[1].line, None);
        assert_eq!(pr.head, "abc");
    }

    #[test]
    fn conversation_is_the_description_then_comments_and_reviews_by_time() {
        let info = r#"{"title":"T","user":{"login":"a"},"body":"Why. ","head":{"sha":"abc","ref":"fix"},"base":{"ref":"main"}}"#;
        let issue = r#"[{"user":{"login":"b"},"body":"later","created_at":"2026-01-03T00:00:00Z"}]"#;
        let reviews = r#"[{"user":{"login":"c"},"body":"","state":"APPROVED","submitted_at":"2026-01-02T00:00:00Z"},
            {"user":{"login":"d"},"body":"","state":"COMMENTED","submitted_at":"2026-01-01T00:00:00Z"}]"#;
        let owner = Owner { rules: &[], login: "me", teams: &[] };
        let pr = pr("o/r#1", info, &[], &[], &[issue.into()], &[reviews.into()], &owner).unwrap();
        let said: Vec<_> = pr.conversation.iter().map(|c| (c.author.as_str(), c.body.as_str())).collect();
        assert_eq!(said, [("a · description", "Why."), ("c · approved", ""), ("b", "later")]);
        assert_eq!(pr.conversation[1].decision, Some(Decision::Approved));
        assert_eq!(pr.conversation[1].at, "2026-01-02T00:00:00Z");
        assert_eq!((pr.from.as_str(), pr.into.as_str()), ("fix", "main"));
    }

    #[test]
    fn a_thread_is_listed_under_the_review_that_raised_it() {
        let info = r#"{"title":"T","user":{"login":"a"},"body":"Why.","head":{"sha":"abc","ref":"fix"},"base":{"ref":"main"}}"#;
        let comments = r#"[{"id":1,"path":"a.rs","line":2,"body":"rename","pull_request_review_id":7},
            {"id":2,"path":"a.rs","line":2,"body":"done","in_reply_to_id":1,"pull_request_review_id":8},
            {"id":3,"path":"b.rs","line":5,"body":"alone"}]"#;
        let reviews = r#"[{"id":7,"user":{"login":"c"},"body":"","state":"COMMENTED","submitted_at":"2026-01-02T00:00:00Z"},
            {"id":8,"user":{"login":"a"},"body":"","state":"COMMENTED","submitted_at":"2026-01-03T00:00:00Z"}]"#;
        let owner = Owner { rules: &[], login: "me", teams: &[] };
        let pr = pr("o/r#1", info, &[], &[comments.into()], &[], &[reviews.into()], &owner).unwrap();
        let said: Vec<_> = pr.conversation.iter().map(|c| c.author.as_str()).collect();
        assert_eq!(said, ["a · description", "c · reviewed"], "a review that only replied isn't shown");
        assert_eq!(pr.threads.iter().map(|t| t.note).collect::<Vec<_>>(), [Some(1), None]);
    }

    #[test]
    fn reads_people_and_teams() {
        assert!(people_query("o/r", "ann").contains(r#"assignableUsers(first: 15, query: "ann")"#));
        let json = r#"{"data":{"repository":{"assignableUsers":{"nodes":[{"login":"ann1","name":"Ann Lee"},{"login":"x","name":null}]}},
            "organization":null},"errors":[{"message":"no org"}]}"#;
        assert_eq!(people(json), [("ann1".into(), "Ann Lee".into()), ("x".into(), String::new())]);
    }

    #[test]
    fn reads_timeline_events() {
        let json = r#"{"data":{"repository":{"pullRequest":{"timelineItems":{"nodes":[
            {"__typename":"PullRequestCommit","commit":{"oid":"abcdef123","messageHeadline":"Fix it","committedDate":"t1",
              "author":{"name":"Al","user":{"login":"al","avatarUrl":"av"}}}},
            {"__typename":"ReviewRequestedEvent","createdAt":"t2","actor":{"login":"al","avatarUrl":"av"},
              "requestedReviewer":{"combinedSlug":"o/data","avatarUrl":"tav"}},
            {"__typename":"LabeledEvent","createdAt":"t3","actor":null,"label":{"name":"bug"}},
            {"__typename":"SomethingNew","createdAt":"t4"}]}}}}}"#;
        assert_eq!(events(r#"{"errors":[{"message":"bad"}]}"#), Err("bad".into()));
        assert_eq!(subscription(r#"{"data":{"repository":{"pullRequest":{"viewerSubscription":"IGNORED"}}}}"#).as_deref(), Some("IGNORED"));
        let shown: Vec<_> = events(json).unwrap().iter().map(|e| format!("{} {} {:?} {} {}", e.actor, e.action, e.subject, e.detail, e.at)).collect();
        assert_eq!(
            shown,
            [
                "al committed None abcdef1 Fix it t1",
                r#"al requested a review from Some(("o/data", "tav"))  t2"#,
                "ghost added the label None bug t3",
            ]
        );
    }

    #[test]
    fn reads_search_results_without_ignored_prs() {
        assert!(search_query(&[(2, "is:pr author:@me")]).contains(r#"s2: search(type: ISSUE, first: 100, query: "is:pr author:@me")"#));
        let json = r#"{"data":{"s0":{"nodes":[
            {"number":3,"title":"A","url":"u","updatedAt":"t","viewerSubscription":"UNSUBSCRIBED","repository":{"nameWithOwner":"o/r"}},
            {"number":4,"title":"B","url":"u","updatedAt":"t","viewerSubscription":"IGNORED","repository":{"nameWithOwner":"o/r"}}]},
            "s1":{"nodes":[{}]}}}"#;
        let found = found(json, &[0, 1]).unwrap();
        assert_eq!(found.len(), 1, "ignored, and not a PR");
        assert_eq!((found[0].key().as_deref(), found[0].section, found[0].is_notification()), (Some("o/r#3"), Some(0), false));
    }

    #[test]
    fn reviewers_body_splits_teams() {
        let names = ["o/data".to_string(), "bob".to_string()];
        assert_eq!(reviewers_body(&names), r#"{"reviewers":["bob"],"team_reviewers":["data"]}"#);
    }

    #[test]
    fn review_body_has_ranges() {
        let review = Review {
            commit: "abc".into(),
            verdict: Some(Verdict::Approve),
            body: String::new(),
            drafts: vec![Draft { path: "a".into(), side: Side::Right, line: 5, start: Some((Side::Right, 3)), body: "hm".into() }],
        };
        let v: Value = serde_json::from_str(&review_body(&review)).unwrap();
        assert_eq!(v["event"], "APPROVE");
        assert_eq!(v["comments"][0]["start_line"], 3);
        assert_eq!(v["comments"][0]["side"], "RIGHT");
    }
}
