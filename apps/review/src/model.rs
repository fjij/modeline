//! The local model: what GitHub last told us (`Inbox`, `Pr`) and what you've changed since (`Edits`).
//! Edits never wait on the network. `plan` turns them into the API calls that `:w` makes.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::diff::{Hunk, Side};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Me {
    pub login: String,
    /// "org/slug" for each team you're on.
    pub teams: Vec<String>,
}

impl Me {
    /// Your login, then your teams.
    pub fn names(&self) -> Vec<String> {
        std::iter::once(self.login.clone()).chain(self.teams.clone()).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Notification {
    pub id: String,
    pub reason: String,
    pub unread: bool,
    pub updated_at: String,
    pub title: String,
    pub repo: String,
    /// The PR number, for notifications about a PR.
    pub pr: Option<u64>,
    /// The issue number, for notifications about an issue.
    #[serde(default)]
    pub issue: Option<u64>,
    pub url: String,
    /// For a PR a section's search found rather than a notification, which section.
    #[serde(default)]
    pub section: Option<usize>,
}

impl Notification {
    /// Whether this is a real notification, which can be marked done.
    pub fn is_notification(&self) -> bool {
        self.section.is_none()
    }

    pub fn key(&self) -> Option<String> {
        self.pr.map(|n| pr_key(&self.repo, n))
    }

    /// Like `key`, for an issue.
    pub fn issue_key(&self) -> Option<String> {
        self.issue.map(|n| pr_key(&self.repo, n))
    }
}

pub fn pr_key(repo: &str, number: u64) -> String {
    format!("{repo}#{number}")
}

/// The PR key in a GitHub PR URL like https://github.com/o/r/pull/12/files, or in "o/r#12".
pub fn parse_pr(text: &str) -> Option<String> {
    let text = text.trim();
    let (repo, number) = match text.split_once("github.com/") {
        Some((_, path)) => {
            let parts: Vec<&str> = path.split(['/', '?', '#']).collect();
            match parts[..] {
                [owner, name, "pull", number, ..] => (format!("{owner}/{name}"), number),
                _ => return None,
            }
        }
        None => {
            let (repo, number) = text.split_once('#')?;
            (repo.to_string(), number)
        }
    };
    let number: u64 = number.parse().ok()?;
    (repo.split('/').count() == 2 && !repo.starts_with('/') && !repo.ends_with('/')).then(|| pr_key(&repo, number))
}

/// A PR's stats, fetched for every PR in the inbox.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub additions: u64,
    pub deletions: u64,
    pub files: u64,
    /// OPEN, CLOSED or MERGED.
    pub state: String,
    pub draft: bool,
    /// APPROVED, CHANGES_REQUESTED or REVIEW_REQUIRED.
    pub decision: Option<String>,
    /// SUCCESS, FAILURE, PENDING, ...
    pub ci: Option<String>,
    pub author: String,
    /// The author's profile picture.
    #[serde(default)]
    pub avatar: String,
    /// The head commit, which an approval from the inbox attaches to.
    pub head: String,
    /// GitHub's id for the PR, which subscribing to it needs.
    #[serde(default)]
    pub node: String,
    /// Waiting in the merge queue, or set to merge by itself once it can.
    #[serde(default)]
    pub queued: bool,
    #[serde(default)]
    pub auto_merge: bool,
    /// The first 100 files, to count the ones you own.
    pub changes: Vec<Change>,
    /// Review requests nobody has answered yet.
    #[serde(default)]
    pub requested: Vec<Request>,
    /// Each reviewer's latest approval or change request.
    #[serde(default)]
    pub reviews: Vec<Opinion>,
}

impl Summary {
    /// Applies review requests that were written to GitHub.
    pub fn apply(&mut self, requests: &Requests) {
        self.requested.retain(|r| !requests.remove.contains(&r.name));
        let added = requests.add.iter().map(|name| Request { name: name.clone(), code_owner: false, avatar: avatar_of(name) });
        self.requested.extend(added);
    }

    /// Who has approved: logins, and the "org/slug" teams they approved for.
    pub fn approvers(&self) -> Vec<String> {
        self.reviews.iter().filter(|r| r.approved).flat_map(|r| std::iter::once(r.login.clone()).chain(r.teams.clone())).collect()
    }
}

/// Where GitHub serves a login's profile picture. Teams have none this way.
pub fn avatar_of(name: &str) -> String {
    if name.contains('/') { String::new() } else { format!("https://github.com/{name}.png?size=64") }
}

/// Someone asked to review a PR.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// A login, or "org/slug" for a team.
    pub name: String,
    /// Asked because CODEOWNERS names them.
    pub code_owner: bool,
    /// Their profile picture, or the team's.
    #[serde(default)]
    pub avatar: String,
}

/// A reviewer's latest say on a PR.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Opinion {
    pub login: String,
    /// Approved, or else requested changes.
    pub approved: bool,
    /// The "org/slug" teams it counts for as a code owner.
    pub teams: Vec<String>,
    #[serde(default)]
    pub avatar: String,
}

/// One file's line counts in a `Summary`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    pub additions: u64,
    pub deletions: u64,
}

/// The files you own in a PR, and their line counts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Owned {
    pub files: usize,
    pub additions: u64,
    pub deletions: u64,
}

/// Everything the inbox shows, as GitHub last reported it.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Inbox {
    pub me: Me,
    pub notifications: Vec<Notification>,
    pub summaries: HashMap<String, Summary>,
    /// CODEOWNERS text by repo.
    pub codeowners: HashMap<String, String>,
    /// Who opened each issue a notification is about, by "owner/repo#number".
    #[serde(default)]
    pub issue_authors: HashMap<String, Author>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Author {
    pub login: String,
    /// Their profile picture.
    pub avatar: String,
}

impl Inbox {
    /// The notification about PR `key`, or else the row a section's search found it in.
    pub fn notification_for(&self, key: &str) -> Option<&Notification> {
        let about = |n: &&Notification| n.key().as_deref() == Some(key);
        self.notifications.iter().filter(about).find(|n| n.is_notification()).or_else(|| self.notifications.iter().find(about))
    }
}

/// How you've arranged a search section's PRs. Kept in this app: GitHub never sees it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shelf {
    /// The PRs in no folder that you've placed, in order. The rest come before them.
    pub loose: Vec<String>,
    pub folders: Vec<Folder>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub name: String,
    pub prs: Vec<String>,
}

/// Where PRs go among a folder's, or among the PRs in no folder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot<'a> {
    First,
    Last,
    Before(&'a str),
    After(&'a str),
}

impl Shelf {
    /// Takes PRs `keys` out of wherever they sit.
    pub fn remove(&mut self, keys: &[String]) {
        let lists = std::iter::once(&mut self.loose).chain(self.folders.iter_mut().map(|f| &mut f.prs));
        lists.for_each(|list| list.retain(|k| !keys.contains(k)));
    }

    /// Puts PRs `keys` at `spot` in `folder`, or among the PRs in no folder. A missing folder or neighbour
    /// puts them last.
    pub fn put(&mut self, keys: &[String], folder: Option<&str>, spot: Spot) {
        let list = match folder.and_then(|name| self.folders.iter_mut().find(|f| f.name == name)) {
            Some(folder) => &mut folder.prs,
            None => &mut self.loose,
        };
        let beside = |key: &str| list.iter().position(|k| k == key);
        let at = match spot {
            Spot::First => Some(0),
            Spot::Last => None,
            Spot::Before(key) => beside(key),
            Spot::After(key) => beside(key).map(|i| i + 1),
        };
        let at = at.unwrap_or(list.len());
        list.splice(at..at, keys.iter().cloned());
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub path: String,
    /// Where it was before the PR moved or renamed it.
    pub from: Option<String>,
    pub status: String,
    pub additions: u64,
    pub deletions: u64,
    /// Empty for binary files and diffs too big for GitHub to send.
    pub hunks: Vec<Hunk>,
    pub mine: bool,
    /// Marked `linguist-generated` in the repo's .gitattributes: it starts folded.
    pub generated: bool,
    /// How many lines the file has at the PR's head, once fetched to show more around the diff.
    pub lines: Option<u32>,
    /// GitHub's hash of its contents at the PR's head: it changes when the file does.
    pub sha: String,
}

/// A moved file's old and new paths as one, with the folders they share written once, like git does:
/// "src/{old → new}/main.rs".
pub fn moved(from: &str, to: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (from.split('/').collect(), to.split('/').collect());
    let shortest = a.len().min(b.len());
    let before = a.iter().zip(&b).take_while(|(x, y)| x == y).count().min(shortest - 1);
    let after = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count().min(shortest - before);
    if before + after == 0 {
        return format!("{from} → {to}");
    }
    let middle = format!("{{{} → {}}}", a[before..a.len() - after].join("/"), b[before..b.len() - after].join("/"));
    a[..before].iter().copied().chain([middle.as_str()]).chain(a[a.len() - after..].iter().copied()).collect::<Vec<_>>().join("/")
}

impl File {
    /// The path its header shows: for a moved file, its old and new paths as one.
    pub fn shown_path(&self) -> String {
        self.from.as_ref().map_or_else(|| self.path.clone(), |from| moved(from, &self.path))
    }

    /// How the PR changed the file, when it did more than modify it: a file that changed folders was moved,
    /// and one that only changed its name was renamed.
    pub fn change(&self) -> &str {
        let folder = |path: &str| path.rsplit_once('/').map_or("", |(folder, _)| folder).to_string();
        match (&self.from, self.status.as_str()) {
            (Some(from), _) if folder(from) != folder(&self.path) => "moved",
            (Some(_), _) => "renamed",
            (None, "modified") => "",
            (None, status) => status,
        }
    }

    /// What to say in place of a diff when there's none.
    pub fn no_diff(&self) -> &'static str {
        match (&self.from, self.additions + self.deletions) {
            (Some(_), 0) => "Moved without changes.",
            _ => "No diff shown: binary, or too big for GitHub to send.",
        }
    }

    /// Whether there may be lines below the last hunk to show. Added files are all diff, and removed ones
    /// aren't at the head.
    pub fn more_below(&self) -> bool {
        let whole = matches!(self.status.as_str(), "added" | "removed");
        !whole && !self.hunks.is_empty() && self.lines.is_none_or(|n| crate::diff::hidden_below(&self.hunks, n) > 0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    pub author: String,
    /// What the review this comes from decided, for reviews shown in the conversation.
    pub decision: Option<Decision>,
    /// The author's profile picture.
    pub avatar: String,
    pub body: String,
    /// When it was posted, as an ISO time.
    pub at: String,
    /// Its page on GitHub.
    pub url: String,
    /// What editing it needs. None for what can't be edited.
    pub written: Option<Written>,
    /// Whether `body` is your edit, waiting to be written.
    pub edited: bool,
    /// On a thread's first comment: whether the thread shows as resolved.
    pub resolved: bool,
}

impl Comment {
    /// Who wrote it: `author` also says what they did, like "bob · approved".
    pub fn login(&self) -> &str {
        self.author.split(" · ").next().unwrap_or_default()
    }
}

/// A comment or description as GitHub has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    /// Where on GitHub's API it's edited, like "repos/o/r/issues/comments/12".
    pub path: String,
    /// Who wrote it.
    pub login: String,
    /// Its text as written, and as shown: with its attachments' links signed.
    pub raw: String,
    pub shown: String,
}

/// Your new text for a comment or a description, waiting to be written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rewrite {
    /// The PR it's on.
    pub key: String,
    pub body: String,
}

/// A thread you've resolved, or unresolved, waiting to be written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Resolve {
    /// The PR it's on.
    pub key: String,
    pub to: bool,
}

/// What a submitted review decided.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Decision {
    Approved,
    ChangesRequested,
    Dismissed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Thread {
    /// Its first comment's id, and the thread's own id for resolving it: empty until known.
    pub id: u64,
    pub node: String,
    /// Whether GitHub has it as resolved.
    pub resolved: bool,
    pub path: String,
    pub side: Side,
    /// None when later commits moved the code away (outdated).
    pub line: Option<u32>,
    pub comments: Vec<Comment>,
    /// The review that raised it, by where that review is in the conversation. It's listed under it there.
    pub note: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pr {
    pub key: String,
    /// The title shown: yours while a change to it waits to be written, else `titled`, as GitHub has it.
    pub title: String,
    pub titled: String,
    pub author: String,
    /// The head commit the diff was fetched at. Comments attach to it.
    pub head: String,
    /// The branch it merges from, and the one it merges into.
    pub from: String,
    pub into: String,
    pub url: String,
    pub files: Vec<File>,
    pub threads: Vec<Thread>,
    /// The description, then comments and reviews not on a line, oldest first.
    pub conversation: Vec<Comment>,
    /// Everything else on the PR's timeline, oldest first.
    pub events: Vec<Event>,
    /// Whether you get notifications for it: SUBSCRIBED, UNSUBSCRIBED or IGNORED. None until known.
    pub subscription: Option<String>,
    /// Where it stands. None until known.
    pub status: Option<Status>,
    /// Its description as GitHub has it: the text as written, and the comment the conversation shows for it,
    /// if it isn't empty.
    pub body: String,
    pub description: Option<Comment>,
    /// Whether the conversation starts with the description.
    pub described: bool,
}

impl Pr {
    /// Where on GitHub's API the description is edited.
    pub fn description_path(&self) -> String {
        let (repo, number) = self.key.split_once('#').unwrap_or((&self.key, ""));
        format!("repos/{repo}/pulls/{number}")
    }

    /// Shows the description and comments as you've edited them, or as GitHub has them. `edit` gives your
    /// new text for what's at a path, if you've edited it.
    /// Where on GitHub's API a reply to the thread whose first comment is `thread` is made. A reply you've
    /// written and not sent is an edit at this path.
    pub fn reply_path(&self, thread: u64) -> String {
        format!("{}/comments/{thread}/replies", self.description_path())
    }

    /// Where a change of title is kept among your edits: it's written to the same place as the description.
    pub fn title_path(&self) -> String {
        format!("{}#title", self.description_path())
    }

    pub fn apply<'e>(&mut self, edit: impl Fn(&str) -> Option<&'e str>, me: &str) {
        self.title = edit(&self.title_path()).map_or_else(|| self.titled.clone(), str::to_string);
        // A reply of yours waiting to be sent shows last in its thread.
        for t in 0..self.threads.len() {
            let path = self.reply_path(self.threads[t].id);
            self.threads[t].comments.retain(|c| c.written.as_ref().is_none_or(|w| w.path != path));
            if edit(&path).is_some() {
                let written = Written { path, login: me.to_string(), raw: String::new(), shown: String::new() };
                self.threads[t].comments.push(Comment { author: me.to_string(), decision: None, avatar: avatar_of(me), body: String::new(), at: String::new(), url: String::new(), written: Some(written), edited: true, resolved: false });
            }
        }
        let path = self.description_path();
        // The description is a comment only while it has words, so it comes and goes.
        let edited = edit(&path).map(|text| Comment {
            author: format!("{} · description", self.author),
            decision: None,
            avatar: avatar_of(&self.author),
            body: text.to_string(),
            at: self.description.as_ref().map_or(String::new(), |d| d.at.clone()),
            url: self.url.clone(),
            written: Some(Written { path: path.clone(), login: self.author.clone(), raw: self.body.clone(), shown: String::new() }),
            edited: true,
            resolved: false,
        });
        if self.described {
            self.conversation.remove(0);
        }
        let shown = edited.or_else(|| self.description.clone());
        self.described = shown.is_some();
        self.conversation.splice(0..0, shown);
        let comments = self.conversation.iter_mut().skip(self.described as usize).chain(self.threads.iter_mut().flat_map(|t| &mut t.comments));
        for c in comments {
            let Some(written) = &c.written else { continue };
            let new = edit(&written.path);
            c.edited = new.is_some();
            c.body = new.map_or_else(|| written.shown.clone(), str::to_string);
        }
    }

    /// Shows each thread as resolved or not: the way `to` says you've set it, or as GitHub has it.
    pub fn settle(&mut self, to: impl Fn(&str) -> Option<bool>) {
        for t in &mut self.threads {
            let resolved = to(&t.node).unwrap_or(t.resolved);
            t.comments.iter_mut().take(1).for_each(|c| c.resolved = resolved);
        }
    }
}

/// Where a PR stands on its way to being merged.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// OPEN, CLOSED or MERGED.
    pub state: String,
    pub draft: bool,
    /// Waiting in the merge queue.
    pub queued: bool,
    /// Set to merge by itself once it can.
    pub auto_merge: bool,
    /// It can't merge until its conflicts are resolved.
    pub conflicts: bool,
}

impl Summary {
    /// Where the PR stands, as far as the inbox knows: conflicts only show once it's opened.
    pub fn status(&self) -> Status {
        Status { state: self.state.clone(), draft: self.draft, queued: self.queued, auto_merge: self.auto_merge, conflicts: false }
    }
}

impl Status {
    /// "Open", "Draft", "Merged" or "Closed".
    pub fn word(&self) -> &'static str {
        match (self.state.as_str(), self.draft) {
            ("MERGED", _) => "Merged",
            ("CLOSED", _) => "Closed",
            (_, true) => "Draft",
            _ => "Open",
        }
    }

    /// Whether the PR can make the change `to` from where it stands.
    pub fn allows(&self, to: Transition) -> bool {
        let ready = self.state == "OPEN" && !self.draft;
        match to {
            Transition::Ready => self.state == "OPEN" && self.draft,
            Transition::Draft => ready,
            Transition::Merge | Transition::AutoMerge | Transition::Queue => ready && !self.queued,
            Transition::Close => self.state == "OPEN",
            Transition::Reopen => self.state == "CLOSED",
        }
    }

    /// "Open", "Draft", "Merged" or "Closed", then what else is going on.
    pub fn label(&self) -> String {
        let state = self.word();
        let more = [(self.queued, "in merge queue"), (self.auto_merge, "auto-merge on"), (self.conflicts, "conflicts")];
        std::iter::once(state).chain(more.into_iter().filter(|(on, _)| *on && self.state == "OPEN").map(|(_, what)| what)).collect::<Vec<_>>().join(" · ")
    }
}

/// A change to where a PR stands, waiting to be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Transition {
    Ready,
    Draft,
    /// Merge, whichever way works when it's written: at once, or one of the two ways below.
    Merge,
    /// Merge by itself once it can.
    AutoMerge,
    /// Merge through the branch's merge queue.
    Queue,
    /// Close without merging, and open again.
    Close,
    Reopen,
}

impl Transition {
    /// The changes you can ask for.
    pub const ALL: [Transition; 5] = [Transition::Ready, Transition::Draft, Transition::Merge, Transition::Close, Transition::Reopen];

    pub fn verb(&self) -> &'static str {
        match self {
            Transition::Ready => "ready for review",
            Transition::Draft => "to draft",
            Transition::Merge => "merge",
            Transition::AutoMerge => "auto-merge",
            Transition::Queue => "merge queue",
            Transition::Close => "close",
            Transition::Reopen => "reopen",
        }
    }
}

/// Something that happened on a PR besides comments and reviews, like "alice added the label bug".
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub actor: String,
    pub avatar: String,
    /// What they did, like "requested a review from".
    pub action: String,
    /// Who it was done to, with their picture, when it's a person or team.
    pub subject: Option<(String, String)>,
    /// The rest, like a label's name or a commit's message.
    pub detail: String,
    /// When, as an ISO time.
    pub at: String,
    /// The page it's about, like a commit or the PR that mentioned this one. Empty when there's none.
    pub url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Verdict {
    Approve,
    RequestChanges,
    Comment,
}

impl Verdict {
    pub fn event(self) -> &'static str {
        match self {
            Verdict::Approve => "APPROVE",
            Verdict::RequestChanges => "REQUEST_CHANGES",
            Verdict::Comment => "COMMENT",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Verdict::Approve => "approve",
            Verdict::RequestChanges => "request changes",
            Verdict::Comment => "comment",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub path: String,
    pub side: Side,
    pub line: u32,
    /// The first line, for a comment on a range.
    pub start: Option<(Side, u32)>,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Review {
    pub commit: String,
    pub verdict: Option<Verdict>,
    pub body: String,
    pub drafts: Vec<Draft>,
}

/// What you've changed locally. Undo and redo step through copies of this.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Edits {
    /// Notification ids to mark done.
    pub done: BTreeSet<String>,
    /// Reviews to submit, by PR key.
    pub reviews: BTreeMap<String, Review>,
    /// Review requests to change, by PR key.
    #[serde(default)]
    pub requests: BTreeMap<String, Requests>,
    /// How you want GitHub to notify you about PRs, by key. Named apart from an older on/off field, so edits
    /// saved with that one still load.
    #[serde(default)]
    pub subscribe: BTreeMap<String, Subscription>,
    /// Where you want PRs to stand: ready, draft, merged and so on, by key.
    #[serde(default)]
    pub transitions: BTreeMap<String, Transition>,
    /// Descriptions and comments you've edited, by where on GitHub's API each is edited.
    #[serde(default)]
    pub rewrites: BTreeMap<String, Rewrite>,
    /// By thread id.
    #[serde(default)]
    pub resolves: BTreeMap<String, Resolve>,
}

/// How much GitHub tells you about a PR, as GitHub's API names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Subscription {
    /// Everything that happens.
    Subscribed,
    /// Only when you take part or are @mentioned.
    Unsubscribed,
    /// Nothing. The inbox's searches leave these out too.
    Ignored,
}

impl Subscription {
    pub fn api(self) -> &'static str {
        match self {
            Subscription::Subscribed => "SUBSCRIBED",
            Subscription::Unsubscribed => "UNSUBSCRIBED",
            Subscription::Ignored => "IGNORED",
        }
    }

    /// The change to it, waiting to be written: "subscribe", "unsubscribe" or "ignore".
    pub fn verb(self) -> &'static str {
        match self {
            Subscription::Subscribed => "subscribe",
            Subscription::Unsubscribed => "unsubscribe",
            Subscription::Ignored => "ignore",
        }
    }
}

/// Review requests to change on a PR. Names are logins, or "org/slug" for teams.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Requests {
    /// People and teams to ask for a review.
    pub add: BTreeSet<String>,
    /// Requests to take back.
    pub remove: BTreeSet<String>,
}

impl Edits {
    /// What you've edited on PR `key`, like "description · 2 comments", or nothing.
    pub fn rewritten(&self, key: &str) -> Option<String> {
        let paths: Vec<&String> = self.rewrites.iter().filter(|(_, r)| r.key == key).map(|(path, _)| path).collect();
        let comments = paths.iter().filter(|path| path.contains("/comments/") || path.contains("/reviews/")).count();
        let title = paths.iter().any(|path| path.ends_with("#title")).then(|| "title".to_string());
        let description = (paths.len() > comments + title.iter().count()).then(|| "description".to_string());
        let comments = match comments {
            0 => None,
            1 => Some("1 comment".to_string()),
            n => Some(format!("{n} comments")),
        };
        let threads = match self.resolves.values().filter(|r| r.key == key).count() {
            0 => None,
            1 => Some("1 thread".to_string()),
            n => Some(format!("{n} threads")),
        };
        Some([title, description, comments, threads].into_iter().flatten().collect::<Vec<_>>().join(" · ")).filter(|label| !label.is_empty())
    }

    /// Marks all of `ids` done, or if they all are already, none of them.
    /// Drops every edit to PR `key`. Marking its notification done isn't one.
    pub fn drop_pr(&mut self, key: &str) {
        self.reviews.remove(key);
        self.requests.remove(key);
        self.subscribe.remove(key);
        self.transitions.remove(key);
        self.rewrites.retain(|_, r| r.key != key);
        self.resolves.retain(|_, r| r.key != key);
    }

    pub fn toggle_done(&mut self, ids: &[String]) {
        if ids.iter().all(|id| self.done.contains(id)) {
            ids.iter().for_each(|id| {
                self.done.remove(id);
            });
        } else {
            self.done.extend(ids.iter().cloned());
        }
    }


    /// Asks `name` to review `key`, or keeps their request if it was going to be taken back.
    pub fn request(&mut self, key: &str, name: &str) {
        self.requests_of(key, |r| {
            if !r.remove.remove(name) {
                r.add.insert(name.to_string());
            }
        });
    }

    /// Takes back the request for `name` to review `key`: one about to be made, or one GitHub has.
    /// Doing it again keeps GitHub's.
    pub fn unrequest(&mut self, key: &str, name: &str) {
        self.requests_of(key, |r| {
            if !r.add.remove(name) && !r.remove.remove(name) {
                r.remove.insert(name.to_string());
            }
        });
    }

    fn requests_of(&mut self, key: &str, f: impl FnOnce(&mut Requests)) {
        let requests = self.requests.entry(key.to_string()).or_default();
        f(requests);
        if requests.add.is_empty() && requests.remove.is_empty() {
            self.requests.remove(key);
        }
    }

    /// Takes back the edit that `op` would write.
    pub fn drop_op(&mut self, op: &Op) {
        match op {
            Op::Submit { key, .. } => _ = self.reviews.remove(key),
            Op::Request { key, .. } => _ = self.requests.remove(key),
            Op::Subscribe { key, .. } => _ = self.subscribe.remove(key),
            Op::Transition { key, .. } => _ = self.transitions.remove(key),
            Op::Rewrite { path, .. } => _ = self.rewrites.remove(path),
            Op::Resolve { node, .. } => _ = self.resolves.remove(node),
            Op::Done { id } => _ = self.done.remove(id),
        }
    }

    /// Changes the review of `key`, starting one at `commit` if needed. Drops it if left empty.
    pub fn review(&mut self, key: &str, commit: &str, f: impl FnOnce(&mut Review)) {
        let empty = || Review { commit: commit.to_string(), verdict: None, body: String::new(), drafts: Vec::new() };
        let review = self.reviews.entry(key.to_string()).or_insert_with(empty);
        f(review);
        if review.verdict.is_none() && review.body.is_empty() && review.drafts.is_empty() {
            self.reviews.remove(key);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Submit { key: String, review: Review },
    Request { key: String, requests: Requests },
    /// `node` is the PR's GraphQL id.
    Subscribe { key: String, node: String, to: Subscription },
    Transition { key: String, to: Transition },
    /// `path` is where on GitHub's API the description or comment is edited.
    Rewrite { key: String, path: String, body: String },
    Resolve { key: String, node: String, to: bool },
    Done { id: String },
}

/// The API calls that make GitHub match `edits`, in chains: each chain runs in order and stops at its
/// first failure, and chains run side by side. A PR's review requests, review, subscription and change of
/// state go before marking its notification done, in that order: you approve before you merge.
impl Op {
    /// The PR it's for, if it's for one.
    pub fn key(&self) -> Option<&str> {
        match self {
            Op::Submit { key, .. } | Op::Request { key, .. } | Op::Subscribe { key, .. } | Op::Transition { key, .. } | Op::Rewrite { key, .. } | Op::Resolve { key, .. } => Some(key),
            Op::Done { .. } => None,
        }
    }
}

pub fn plan(edits: &Edits, inbox: &Inbox) -> Vec<Vec<Op>> {
    let exists = |id: &String| inbox.notifications.iter().any(|n| &n.id == id && n.is_notification());
    let mut linked = BTreeSet::new();
    let keys: BTreeSet<&String> = edits.reviews.keys().chain(edits.requests.keys()).chain(edits.subscribe.keys()).chain(edits.transitions.keys()).chain(edits.rewrites.values().map(|r| &r.key)).chain(edits.resolves.values().map(|r| &r.key)).collect();
    let mut chains: Vec<Vec<Op>> = keys
        .into_iter()
        .map(|key| {
            let requests = edits.requests.get(key).map(|r| Op::Request { key: key.clone(), requests: r.clone() });
            let review = edits.reviews.get(key).map(|r| Op::Submit { key: key.clone(), review: r.clone() });
            let node = inbox.summaries.get(key).map(|s| s.node.clone()).unwrap_or_default();
            let subscribe = edits.subscribe.get(key).map(|&to| Op::Subscribe { key: key.clone(), node, to });
            let change = edits.transitions.get(key).map(|&to| Op::Transition { key: key.clone(), to });
            // A reply with no words yet is still being written.
            let said = |(path, r): &(&String, &Rewrite)| r.key == *key && !(path.ends_with("/replies") && r.body.trim().is_empty());
            let rewrites = edits.rewrites.iter().filter(said).map(|(path, r)| Op::Rewrite { key: key.clone(), path: path.clone(), body: r.body.clone() });
            let resolves = edits.resolves.iter().filter(|(_, r)| r.key == *key).map(|(node, r)| Op::Resolve { key: key.clone(), node: node.clone(), to: r.to });
            let mut chain: Vec<Op> = rewrites.chain(resolves).chain(requests).chain(review).chain(subscribe).chain(change).collect();
            if let Some(n) = inbox.notification_for(key).filter(|n| n.is_notification() && edits.done.contains(&n.id)) {
                linked.insert(n.id.clone());
                chain.push(Op::Done { id: n.id.clone() });
            }
            chain
        })
        .collect();
    chains.extend(edits.done.iter().filter(|id| exists(id) && !linked.contains(*id)).map(|id| vec![Op::Done { id: id.clone() }]));
    chains
}

/// Whether a PR drops out of `search` once you review it (`reviewed`), take back review requests
/// (`unrequested`: logins and "org/slug" teams) or `change` where it stands. A review answers your request and
/// your teams'; a merged PR isn't open, and a draft isn't ready. Other searches aren't understood: for them
/// the answer is no.
pub fn leaves(search: &str, reviewed: bool, unrequested: &BTreeSet<String>, change: Option<Transition>, me: &Me) -> bool {
    let gone = |name: &str| unrequested.iter().any(|u| u.eq_ignore_ascii_case(name));
    search.split_whitespace().any(|word| match word.split_once(':') {
        Some(("is", "open")) => matches!(change, Some(Transition::Merge | Transition::Close)),
        Some(("-is", "draft")) | Some(("draft", "false")) => change == Some(Transition::Draft),
        Some(("user-review-requested" | "review-requested", "@me")) => reviewed || gone(&me.login),
        Some(("team-review-requested", team)) => gone(team) || (reviewed && me.teams.iter().any(|t| t.eq_ignore_ascii_case(team))),
        _ => false,
    })
}

/// Forgets edits that GitHub no longer has anything for, like a notification marked done elsewhere.
pub fn prune(edits: &mut Edits, inbox: &Inbox) {
    edits.done.retain(|id| inbox.notifications.iter().any(|n| &n.id == id && n.is_notification()));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification(id: &str, pr: u64) -> Notification {
        Notification {
            id: id.into(),
            reason: "review_requested".into(),
            unread: true,
            updated_at: String::new(),
            title: String::new(),
            repo: "o/r".into(),
            pr: Some(pr),
            issue: None,
            url: String::new(),
            section: None,
        }
    }

    #[test]
    fn toggle_done_marks_all_unless_all_marked() {
        let mut e = Edits::default();
        e.toggle_done(&["a".into()]);
        e.toggle_done(&["a".into(), "b".into()]);
        assert_eq!(e.done.len(), 2);
        e.toggle_done(&["a".into(), "b".into()]);
        assert!(e.done.is_empty());
    }

    #[test]
    fn empty_reviews_disappear() {
        let mut e = Edits::default();
        e.review("o/r#1", "abc", |r| r.verdict = Some(Verdict::Approve));
        assert_eq!(e.reviews.len(), 1);
        e.review("o/r#1", "abc", |r| r.verdict = None);
        assert_eq!(e, Edits::default(), "undo history sees no change");
    }

    #[test]
    fn plan_submits_reviews_before_marking_done() {
        let inbox = Inbox { notifications: vec![notification("1", 10), notification("2", 20)], ..Inbox::default() };
        let mut e = Edits::default();
        e.done.extend(["1".to_string(), "2".to_string(), "gone".to_string()]);
        e.review("o/r#10", "abc", |r| r.verdict = Some(Verdict::Approve));
        let chains = plan(&e, &inbox);
        assert_eq!(chains.len(), 2);
        assert!(matches!(&chains[0][..], [Op::Submit { key, .. }, Op::Done { id }] if key == "o/r#10" && id == "1"));
        assert!(matches!(&chains[1][..], [Op::Done { id }] if id == "2"));
        e.request("o/r#10", "bob");
        e.subscribe.insert("o/r#10".into(), Subscription::Ignored);
        e.subscribe.insert("o/r#20".into(), Subscription::Subscribed);
        let chains = plan(&e, &inbox);
        assert!(matches!(&chains[0][..], [Op::Request { .. }, Op::Submit { .. }, Op::Subscribe { to: Subscription::Ignored, .. }, Op::Done { .. }]));
        assert!(matches!(&chains[1][..], [Op::Subscribe { to: Subscription::Subscribed, .. }, Op::Done { id }] if id == "2"));
        e.drop_op(&chains[0][1]);
        e.drop_op(&chains[1][1]);
        let chains = plan(&e, &inbox);
        assert!(matches!(&chains[0][..], [Op::Request { .. }, Op::Subscribe { .. }, Op::Done { .. }]), "a dropped edit leaves the plan");
        assert!(matches!(&chains[1][..], [Op::Subscribe { .. }]));

        let found = Notification { id: "search:o/r#30".into(), section: Some(0), ..notification("search:o/r#30", 30) };
        let inbox = Inbox { notifications: vec![found], ..Inbox::default() };
        let mut e = Edits::default();
        e.done.insert("search:o/r#30".into());
        e.review("o/r#30", "abc", |r| r.verdict = Some(Verdict::Approve));
        assert!(matches!(&plan(&e, &inbox)[..], [chain] if matches!(&chain[..], [Op::Submit { .. }])), "a PR a search found has no notification to mark done");
    }

    #[test]
    fn shelf_moves_prs_between_folders() {
        let keys = |names: &[&str]| -> Vec<String> { names.iter().map(|n| n.to_string()).collect() };
        let mut shelf = Shelf { loose: keys(&["a", "b"]), folders: vec![Folder { name: "Later".into(), prs: keys(&["c"]) }] };
        shelf.remove(&keys(&["a", "c"]));
        shelf.put(&keys(&["a", "c"]), Some("Later"), Spot::First);
        shelf.put(&keys(&["d"]), Some("Later"), Spot::After("a"));
        shelf.put(&keys(&["e"]), None, Spot::Before("b"));
        shelf.put(&keys(&["f"]), None, Spot::After("gone"));
        assert_eq!((shelf.loose, &shelf.folders[0].prs), (keys(&["e", "b", "f"]), &keys(&["a", "d", "c"])));
    }

    #[test]
    fn reviewing_or_unrequesting_leaves_review_request_searches() {
        let me = Me { login: "me".into(), teams: vec!["o/data".into()] };
        let none = BTreeSet::new();
        let asked = "is:pr is:open user-review-requested:@me";
        assert!(leaves(asked, true, &none, None, &me));
        assert!(leaves(asked, false, &BTreeSet::from(["Me".to_string()]), None, &me));
        assert!(!leaves(asked, false, &BTreeSet::from(["bob".to_string()]), None, &me));
        assert!(leaves("team-review-requested:O/Data", true, &none, None, &me), "a review answers your team's request");
        assert!(!leaves("team-review-requested:o/web", true, &none, None, &me));
        assert!(leaves("team-review-requested:o/web", false, &BTreeSet::from(["o/web".to_string()]), None, &me));
        assert!(!leaves("is:pr author:@me", true, &none, None, &me), "other searches aren't understood");
        assert!(leaves("is:pr is:open author:@me", false, &none, Some(Transition::Merge), &me), "a merged PR isn't open");
        assert!(!leaves("is:pr is:open author:@me", false, &none, Some(Transition::Queue), &me));
        assert!(leaves("is:pr -is:draft", false, &none, Some(Transition::Draft), &me));
        let status = Status { state: "OPEN".into(), draft: false, queued: true, auto_merge: false, conflicts: true };
        assert_eq!(status.label(), "Open · in merge queue · conflicts");
        let allowed = |status: &Status| Transition::ALL.into_iter().filter(|to| status.allows(*to)).collect::<Vec<_>>();
        assert_eq!(allowed(&status), [Transition::Draft, Transition::Close], "queued already");
        assert_eq!(allowed(&Status { draft: true, queued: false, ..status.clone() }), [Transition::Ready, Transition::Close]);
        let open = Status { queued: false, conflicts: false, ..status.clone() };
        assert_eq!(allowed(&open), [Transition::Draft, Transition::Merge, Transition::Close]);
        assert_eq!(allowed(&Status { state: "CLOSED".into(), ..open.clone() }), [Transition::Reopen]);
        assert_eq!(allowed(&Status { state: "MERGED".into(), ..open }), []);
        assert_eq!(Status { state: "MERGED".into(), queued: true, ..status }.label(), "Merged");
    }

    #[test]
    fn moved_files_show_both_paths_as_one() {
        assert_eq!(moved("src/old/main.rs", "src/new/main.rs"), "src/{old → new}/main.rs");
        assert_eq!(moved("src/a.rs", "src/b.rs"), "src/{a.rs → b.rs}");
        assert_eq!(moved("a.rs", "lib/a.rs"), "{ → lib}/a.rs");
        assert_eq!(moved("x/a.rs", "y/b.rs"), "x/a.rs → y/b.rs");
        assert_eq!(moved("a/b/c.rs", "a/c.rs"), "a/{b → }/c.rs");
        let file = |from: &str, path: &str, changed: u64| File {
            path: path.into(),
            from: Some(from.into()),
            status: "renamed".into(),
            additions: changed,
            deletions: 0,
            hunks: Vec::new(),
            sha: String::new(),
            mine: false,
            generated: false,
            lines: None,
        };
        assert_eq!((file("a/x.rs", "b/x.rs", 0).change(), file("a/x.rs", "a/y.rs", 0).change()), ("moved", "renamed"));
        assert_eq!(file("a/x.rs", "b/x.rs", 0).no_diff(), "Moved without changes.");
        assert!(file("a/x.rs", "b/x.rs", 3).no_diff().starts_with("No diff shown"));
    }

    #[test]
    fn reads_pr_urls_and_keys() {
        for text in ["o/r#12", " https://github.com/o/r/pull/12", "github.com/o/r/pull/12/files?w=1", "https://github.com/o/r/pull/12#issuecomment-1"] {
            assert_eq!(parse_pr(text).as_deref(), Some("o/r#12"), "{text}");
        }
        for text in ["r#12", "o/r#x", "https://github.com/o/r/issues/12", "o/r/x#1"] {
            assert_eq!(parse_pr(text), None, "{text}");
        }
    }

    #[test]
    fn requests_undo_each_other() {
        let mut e = Edits::default();
        e.request("k", "bob");
        e.unrequest("k", "bob");
        assert!(e.requests.is_empty(), "taking back a new request drops it");
        e.unrequest("k", "me");
        assert_eq!(e.requests["k"].remove, BTreeSet::from(["me".to_string()]));
        e.request("k", "me");
        assert!(e.requests.is_empty(), "asking again keeps GitHub's request");
    }
}
