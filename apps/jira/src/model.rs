//! The local model: what Jira last told us (`Board`, `Detail`) and what you've changed since (`Edits`).
//! Edits never wait on the network. `plan` turns them into the API calls that `:w` makes. Pure.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Someone in Jira. Nobody, for an issue with no assignee, has an empty `id`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub avatar: String,
}

impl Person {
    pub fn is_nobody(&self) -> bool {
        self.id.is_empty()
    }

    /// Their name, or what to show for nobody.
    pub fn shown(&self) -> &str {
        if self.is_nobody() { "Unassigned" } else { &self.name }
    }
}

/// A sprint an issue is in. No sprint has an `id` of 0.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sprint {
    pub id: u64,
    pub name: String,
    /// The Jira board it was made on, which lists its sprints.
    pub board: u64,
}

impl Sprint {
    pub fn is_none(&self) -> bool {
        self.id == 0
    }

    /// Its name, or what to show for no sprint.
    pub fn shown(&self) -> &str {
        if self.is_none() { "No sprint" } else { &self.name }
    }
}

/// Which of Jira's three kinds a status is, in board order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Category {
    Todo,
    #[default]
    Doing,
    Done,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Issue {
    pub key: String,
    pub summary: String,
    /// Its type: Bug, Task, Story.
    pub kind: String,
    pub status: String,
    pub category: Category,
    pub assignee: Person,
    pub reporter: Person,
    pub priority: String,
    pub labels: Vec<String>,
    pub components: Vec<String>,
    pub versions: Vec<String>,
    /// The issue it's under, like its epic: its key and summary.
    pub parent: String,
    /// The open sprint it's in, and its story points.
    pub sprint: Sprint,
    pub points: Option<f64>,
    pub created: String,
    pub updated: String,
    /// Its page in Jira.
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Comment {
    pub author: Person,
    pub at: String,
    /// As markdown.
    pub body: String,
}

/// A status an issue can move to, and the transition that takes it there.
#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    pub id: String,
    pub to: String,
    pub category: Category,
}

/// What an open issue shows besides its row: fetched when it's opened, or just ahead of that.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail {
    /// As markdown.
    pub description: String,
    pub comments: Vec<Comment>,
    pub transitions: Vec<Transition>,
}

/// The ids of the custom fields the app reads, which differ from site to site.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FieldIds {
    pub sprint: String,
    /// Story points: company-managed and team-managed projects each have their own field.
    pub points: Vec<String>,
}

/// What the views found, as Jira last had it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Board {
    pub me: Person,
    /// The keys each view's JQL found, in its order, by the view's title.
    pub found: BTreeMap<String, Vec<String>>,
    pub issues: BTreeMap<String, Issue>,
    /// Every status seen, with its kind, and their names in the order Jira first listed them.
    pub statuses: BTreeMap<String, Category>,
    pub listed: Vec<String>,
    /// The statuses each project's workflows have, by project key.
    pub workflow: BTreeMap<String, Vec<String>>,
    /// The sprints that are open: the active ones, then the ones to come.
    pub sprints: Vec<Sprint>,
    /// The ids of the ones that are running now.
    pub active: Vec<u64>,
    pub fields: FieldIds,
    /// The site's priorities, highest first.
    pub priorities: Vec<String>,
}

impl Board {
    /// Notes each of `issues`, and its status.
    pub fn learn(&mut self, issues: impl IntoIterator<Item = Issue>) {
        for issue in issues {
            self.note_status(&issue.status, Some(issue.category));
            self.issues.insert(issue.key.clone(), issue);
        }
    }

    /// Notes a status, and its kind if Jira said it.
    pub fn note_status(&mut self, name: &str, category: Option<Category>) {
        if !self.listed.iter().any(|listed| listed == name) {
            self.listed.push(name.to_string());
        }
        match category {
            Some(category) => _ = self.statuses.insert(name.to_string(), category),
            None => _ = self.statuses.entry(name.to_string()).or_default(),
        }
    }

    /// Every status seen, in board order: to do, in progress, done. Within each, they're in the order Jira
    /// first listed them.
    pub fn status_order(&self) -> Vec<String> {
        let mut order: Vec<&String> = self.listed.iter().filter(|name| self.statuses.contains_key(*name)).collect();
        order.sort_by_key(|name| self.statuses[*name]);
        order.into_iter().cloned().collect()
    }
}

/// A change to one of an issue's lists of names, like its labels: the names to add and the ones to take
/// away. Names you didn't touch are left to Jira, so one someone else adds meanwhile stays.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ListEdit {
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

impl ListEdit {
    pub fn is_empty(&self) -> bool {
        self.add.is_empty() && self.remove.is_empty()
    }

    /// The list `has` with the change made.
    pub fn applied(&self, has: &[String]) -> Vec<String> {
        has.iter().filter(|name| !self.remove.contains(name)).chain(self.add.iter().filter(|name| !has.contains(name))).cloned().collect()
    }

    /// Drops what the list `has` already says: a name to add that's there, or one to take away that isn't.
    fn settle(&mut self, has: &[String]) {
        self.add.retain(|name| !has.contains(name));
        self.remove.retain(|name| has.contains(name));
    }

    /// As the plan words it: `labels +urgent −infra`.
    pub fn shown(&self, name: &str) -> Option<String> {
        let words = self.add.iter().map(|add| format!("+{add}")).chain(self.remove.iter().map(|remove| format!("−{remove}")));
        (!self.is_empty()).then(|| format!("{name} {}", words.collect::<Vec<_>>().join(" ")))
    }
}

/// Reads a field, or its default when what's saved isn't in its shape.
fn lenient<'de, D: serde::Deserializer<'de>, T: Default + serde::de::DeserializeOwned>(from: D) -> Result<T, D::Error> {
    let saved = serde_json::Value::deserialize(from)?;
    Ok(serde_json::from_value(saved).unwrap_or_default())
}

/// An issue you've made and not written yet. Until it's written it has a key of its own in the edits, like
/// `+1`, and what else it starts with are changes like any other issue's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewIssue {
    pub project: String,
    /// Its type: Task, Bug.
    pub kind: String,
    pub summary: String,
    /// As you typed it: paragraphs of plain text.
    pub description: String,
    /// The title of the view it was made in, where it shows.
    pub view: String,
}

/// Whether `key` is a new issue's, not one Jira gave.
pub fn is_new(key: &str) -> bool {
    key.starts_with('+')
}

/// A key for the next new issue: one more than the highest in use.
pub fn new_key(edits: &Edits) -> String {
    let highest = edits.keys().filter_map(|key| key.strip_prefix('+')?.parse::<u32>().ok()).max().unwrap_or(0);
    format!("+{}", highest + 1)
}

/// A new issue as Jira will make it, before any of your changes to it: in the status its workflow starts
/// in, `start`, with nobody on it.
pub fn fresh(key: &str, new: &NewIssue, start: (&str, Category)) -> Issue {
    Issue { key: key.into(), summary: new.summary.clone(), kind: new.kind.clone(), status: start.0.into(), category: start.1, ..Issue::default() }
}

/// What you've changed about one issue, not yet written. A field left alone is None.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Change {
    /// For an issue that's yours to make: what it's made as.
    pub new: Option<NewIssue>,
    pub status: Option<String>,
    pub assignee: Option<Person>,
    pub sprint: Option<Sprint>,
    pub priority: Option<String>,
    /// Names to add to and take from the issue's lists. Edits saved as whole lists, as they once were, read
    /// as no edit.
    #[serde(deserialize_with = "lenient")]
    pub labels: ListEdit,
    #[serde(deserialize_with = "lenient")]
    pub components: ListEdit,
    #[serde(deserialize_with = "lenient")]
    pub versions: ListEdit,
    /// Comments to add, oldest first.
    pub comments: Vec<String>,
}

/// Your staged changes, by issue key.
pub type Edits = BTreeMap<String, Change>;

/// Changes `issue` in `edits` as `f` says. A field set back to what Jira has is no longer a change.
pub fn stage(edits: &mut Edits, issue: &Issue, f: impl FnOnce(&mut Change)) {
    let change = edits.entry(issue.key.clone()).or_default();
    f(change);
    fn settle<T: PartialEq>(staged: &mut Option<T>, has: &T) {
        if staged.as_ref() == Some(has) {
            *staged = None;
        }
    }
    settle(&mut change.status, &issue.status);
    settle(&mut change.assignee, &issue.assignee);
    settle(&mut change.sprint, &issue.sprint);
    settle(&mut change.priority, &issue.priority);
    change.labels.settle(&issue.labels);
    change.components.settle(&issue.components);
    change.versions.settle(&issue.versions);
    if *change == Change::default() {
        edits.remove(&issue.key);
    }
}

/// `issue` as it will be once `change` is written. `statuses` tells what kind its new status is.
pub fn applied(issue: &Issue, change: Option<&Change>, statuses: &BTreeMap<String, Category>) -> Issue {
    let Some(change) = change else { return issue.clone() };
    let status = change.status.clone().unwrap_or(issue.status.clone());
    Issue {
        category: statuses.get(&status).copied().unwrap_or(issue.category),
        status,
        assignee: change.assignee.clone().unwrap_or(issue.assignee.clone()),
        sprint: change.sprint.clone().unwrap_or(issue.sprint.clone()),
        priority: change.priority.clone().unwrap_or(issue.priority.clone()),
        labels: change.labels.applied(&issue.labels),
        components: change.components.applied(&issue.components),
        versions: change.versions.applied(&issue.versions),
        ..issue.clone()
    }
}

/// The fields one edit call sets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fields {
    pub priority: Option<String>,
    pub labels: ListEdit,
    pub components: ListEdit,
    pub versions: ListEdit,
}

/// One API call of a `:w`.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// Makes a new issue, with who it's for and its fields: what the call that makes it can say at once.
    Create { key: String, new: NewIssue, assignee: Person, fields: Fields },
    Fields { key: String, fields: Fields },
    Assign { key: String, to: Person },
    Sprint { key: String, to: Sprint },
    Transition { key: String, to: String },
    Comment { key: String, body: String },
}

impl Op {
    pub fn key(&self) -> &str {
        match self {
            Op::Create { key, .. } | Op::Fields { key, .. } | Op::Assign { key, .. } | Op::Sprint { key, .. } | Op::Transition { key, .. } | Op::Comment { key, .. } => key,
        }
    }

    /// The same call, to the issue `to`: what a new issue's calls become once Jira has given it a key.
    pub fn about(&self, to: &str) -> Op {
        let mut op = self.clone();
        match &mut op {
            Op::Create { key, .. } | Op::Fields { key, .. } | Op::Assign { key, .. } | Op::Sprint { key, .. } | Op::Transition { key, .. } | Op::Comment { key, .. } => *key = to.to_string(),
        }
        op
    }
}

/// The calls that write `edits`: a chain for each issue, whose calls run in order. Its fields go first and
/// its comments last, so a comment about a move lands after it. A new issue is made first, with all the
/// one call can say; its sprint, its move to another status and its comments follow.
pub fn plan(edits: &Edits) -> Vec<Vec<Op>> {
    let chain = |(key, change): (&String, &Change)| {
        let key = || key.clone();
        let fields = Fields { priority: change.priority.clone(), labels: change.labels.clone(), components: change.components.clone(), versions: change.versions.clone() };
        let create = change.new.clone().map(|new| Op::Create { key: key(), new, assignee: change.assignee.clone().unwrap_or_default(), fields: fields.clone() });
        let fields = (fields != Fields::default() && create.is_none()).then(|| Op::Fields { key: key(), fields });
        let assign = change.assignee.clone().filter(|_| create.is_none()).map(|to| Op::Assign { key: key(), to });
        let sprint = change.sprint.clone().map(|to| Op::Sprint { key: key(), to });
        let transition = change.status.clone().map(|to| Op::Transition { key: key(), to });
        let comments = change.comments.iter().map(|body| Op::Comment { key: key(), body: body.clone() });
        create.into_iter().chain(fields).chain(assign).chain(sprint).chain(transition).chain(comments).collect()
    };
    edits.iter().map(chain).filter(|chain: &Vec<Op>| !chain.is_empty()).collect()
}

/// Takes back the edit that `op` would write.
pub fn drop_op(edits: &mut Edits, op: &Op) {
    let Some(change) = edits.get_mut(op.key()) else { return };
    match op {
        // Without the issue there's nothing for its other edits to be about.
        Op::Create { .. } => *change = Change::default(),
        Op::Fields { .. } => (change.priority, change.labels, change.components, change.versions) = Default::default(),
        Op::Assign { .. } => change.assignee = None,
        Op::Sprint { .. } => change.sprint = None,
        Op::Transition { .. } => change.status = None,
        Op::Comment { body, .. } => {
            if let Some(at) = change.comments.iter().position(|c| c == body) {
                change.comments.remove(at);
            }
        }
    }
    if *change == Change::default() {
        edits.remove(op.key());
    }
}

/// Folds a call that worked into what we know Jira has, and out of the edits.
pub fn written(board: &mut Board, edits: &mut Edits, op: &Op) {
    let change = edits.get(op.key()).cloned().unwrap_or_default();
    let only = match op {
        Op::Create { .. } => return,
        Op::Fields { .. } => Change { priority: change.priority, labels: change.labels, components: change.components, versions: change.versions, ..Change::default() },
        Op::Assign { to, .. } => Change { assignee: Some(to.clone()), ..Change::default() },
        Op::Sprint { to, .. } => Change { sprint: Some(to.clone()), ..Change::default() },
        Op::Transition { to, .. } => Change { status: Some(to.clone()), ..Change::default() },
        Op::Comment { .. } => Change::default(),
    };
    if let Some(issue) = board.issues.get(op.key()) {
        let now = applied(issue, Some(&only), &board.statuses);
        board.issues.insert(now.key.clone(), now);
    }
    drop_op(edits, op);
}

/// Takes in an issue Jira has just made from the call `op`, under the key `real` at the address `url`. It's
/// Jira's now: it shows in the view it was made in, and what's left of its edits (a sprint, a move, comments)
/// are about `real`. `start` is the status it was made in.
pub fn created(board: &mut Board, edits: &mut Edits, op: &Op, real: &str, url: &str, start: (&str, Category)) {
    let Op::Create { key, new, assignee, fields } = op else { return };
    let made = Change { assignee: Some(assignee.clone()), priority: fields.priority.clone(), labels: fields.labels.clone(), components: fields.components.clone(), versions: fields.versions.clone(), ..Change::default() };
    let issue = Issue { url: url.to_string(), ..applied(&fresh(real, new, start), Some(&made), &board.statuses) };
    board.found.entry(new.view.clone()).or_default().insert(0, real.to_string());
    let left = edits.remove(key).unwrap_or_default();
    let left = Change { status: left.status, sprint: left.sprint, comments: left.comments, ..Change::default() };
    if left != Change::default() {
        edits.insert(real.to_string(), left);
    }
    board.learn([issue]);
}

/// What a view's JQL says simply enough to give a new issue, so it shows in the view it was made in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Presets {
    /// `project = KEY`.
    pub project: Option<String>,
    /// `labels = x`, or the first of `labels in (x, y)`.
    pub labels: Vec<String>,
    /// `assignee = currentUser()`.
    pub mine: bool,
    /// `sprint in openSprints()`.
    pub open_sprint: bool,
}

/// The clauses of `jql` that say plainly what an issue must have: ones joined by AND, before any ORDER BY.
/// A filter with OR or NOT in it could mean anything, so it gives nothing.
pub fn presets(jql: &str) -> Presets {
    let lower = jql.to_lowercase();
    let filter = &jql[..lower.find(" order by ").unwrap_or(jql.len())];
    let words: Vec<String> = filter.to_lowercase().split_whitespace().map(str::to_string).collect();
    if words.iter().any(|word| word == "or" || word == "not") {
        return Presets::default();
    }
    let unquoted = |value: &str| value.trim().trim_matches(['"', '\'']).to_string();
    let mut presets = Presets::default();
    // AND in any case, with spaces around it.
    let mut rest = filter;
    let mut clauses = Vec::new();
    while let Some(at) = rest.to_lowercase().find(" and ") {
        clauses.push(&rest[..at]);
        rest = &rest[at + 5..];
    }
    clauses.push(rest);
    for clause in clauses {
        let squeezed: String = clause.to_lowercase().split_whitespace().collect();
        let value = clause.split_once('=').map(|(_, value)| unquoted(value)).filter(|value| !value.is_empty() && !clause.contains(['!', '<', '>', '~']));
        let listed = clause.split_once('(').and_then(|(_, list)| Some(unquoted(list.split_once(')')?.0.split(',').next()?))).filter(|first| !first.is_empty());
        match () {
            _ if squeezed == "assignee=currentuser()" => presets.mine = true,
            _ if squeezed == "sprintinopensprints()" => presets.open_sprint = true,
            _ if squeezed.starts_with("project=") => presets.project = value.map(|key| key.to_uppercase()),
            _ if squeezed.starts_with("labels=") => presets.labels.extend(value),
            _ if squeezed.starts_with("labelsin(") => presets.labels.extend(listed),
            _ => {}
        }
    }
    presets
}

/// A list's change after what `arg` says on top of it: `+name` or `name` adds, `-name` takes away. Names are
/// apart by commas, or by spaces too unless the field's names can have `spaces` in them.
pub fn list_edit(so_far: &ListEdit, arg: &str, spaces: bool) -> ListEdit {
    let mut edit = so_far.clone();
    let words = arg.split(|c: char| c == ',' || (!spaces && c == ' ')).map(str::trim).filter(|word| !word.is_empty());
    for word in words {
        let (remove, name) = match word.strip_prefix('-') {
            Some(name) => (true, name.trim()),
            None => (false, word.trim_start_matches('+').trim()),
        };
        // The last word on a name wins.
        edit.add.retain(|has| has != name);
        edit.remove.retain(|has| has != name);
        match remove {
            _ if name.is_empty() => {}
            true => edit.remove.push(name.to_string()),
            false => edit.add.push(name.to_string()),
        }
    }
    edit
}

/// Drops every staged edit that Jira already has: after a refresh, what someone else did first isn't yours
/// to write.
pub fn prune(edits: &mut Edits, issues: &BTreeMap<String, Issue>) {
    let staged: Vec<String> = edits.keys().cloned().collect();
    for issue in staged.iter().filter_map(|key| issues.get(key)) {
        stage(edits, issue, |_| {});
    }
}

/// Whether `issue` shows under `filter`: each of its words must fit. `assignee:`, `label:`, `status:`,
/// `sprint:`, `priority:`, `type:` and `component:` look in that field, where `assignee:me` is you and `assignee:none`
/// is nobody. Any other word looks in the key and summary. Case doesn't matter.
pub fn narrows(filter: &str, issue: &Issue, me: &Person) -> bool {
    let has = |text: &str, word: &str| text.to_lowercase().contains(word);
    let any = |list: &[String], word: &str| list.iter().any(|item| has(item, word));
    filter.to_lowercase().split_whitespace().all(|word| match word.split_once(':') {
        Some(("assignee", "me")) => issue.assignee.id == me.id,
        Some(("assignee", "none")) => issue.assignee.is_nobody(),
        Some(("assignee", who)) => has(&issue.assignee.name, who),
        Some(("label", name)) => any(&issue.labels, name),
        Some(("status", name)) => has(&issue.status, name),
        Some(("sprint", "none")) => issue.sprint.is_none(),
        Some(("sprint", name)) => has(&issue.sprint.name, name),
        Some(("priority", name)) => has(&issue.priority, name),
        Some(("type", name)) => has(&issue.kind, name),
        Some(("component", name)) => any(&issue.components, name),
        _ => has(&issue.key, word) || has(&issue.summary, word),
    })
}

/// What a view's issues are grouped by: a list's folds, or a board's columns.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Grouping {
    #[default]
    Status,
    Sprint,
    Assignee,
    None,
}

impl Grouping {
    pub const ALL: [(&'static str, Grouping); 4] = [("status", Grouping::Status), ("sprint", Grouping::Sprint), ("assignee", Grouping::Assignee), ("none", Grouping::None)];

    /// The grouping a config calls `word`.
    pub fn named(word: &str) -> Option<Grouping> {
        Self::ALL.iter().find(|(name, _)| *name == word).map(|(_, grouping)| *grouping)
    }

    /// A sprint group's key: the sprint's id, or nothing for no sprint.
    fn key(self, sprint: u64) -> String {
        Some(sprint).filter(|id| *id != 0).map(|id| id.to_string()).unwrap_or_default()
    }

    /// Which group `issue` is in: its status's name, or its sprint's or assignee's id.
    pub fn of(self, issue: &Issue) -> String {
        match self {
            Grouping::Status => issue.status.clone(),
            Grouping::Sprint => self.key(issue.sprint.id),
            Grouping::Assignee => issue.assignee.id.clone(),
            Grouping::None => String::new(),
        }
    }
}

/// What a group's issues have in common, which an issue moved into the group is given.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Stands {
    /// A status, by the group's key, or nothing at all.
    #[default]
    Status,
    /// A sprint, or no sprint.
    Sprint(Sprint),
    /// An assignee, or nobody.
    Person(Person),
}

/// A group of a view's issues.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    /// What `Grouping::of` says for its issues.
    pub key: String,
    pub title: String,
    /// A status's kind.
    pub category: Option<Category>,
    /// The sprint or person it stands for, whole: a move into it needs no looking up.
    pub stands: Stands,
}

/// The project an issue key is in: DEMO for DEMO-12.
pub fn project_of(key: &str) -> &str {
    key.rsplit_once('-').map_or(key, |(project, _)| project)
}

/// The groups a view has, in order, for the issues `keys` it found. `shown` are the issues as they will be.
/// - Statuses: every status of the issues' projects' workflows, and any the issues have, in board order.
/// - Sprints: the open ones, then no sprint.
/// - Assignees: who has an issue, in the order they come, then nobody.
pub fn groups(grouping: Grouping, board: &Board, keys: &[String], shown: &BTreeMap<String, Issue>) -> Vec<Group> {
    let issues = || keys.iter().flat_map(|key| [board.issues.get(key), shown.get(key)]).flatten();
    // Each sprint and person once, by id.
    let mut seen = std::collections::BTreeSet::new();
    match grouping {
        Grouping::Status => {
            let workflows = keys.iter().filter_map(|key| board.workflow.get(project_of(key))).flatten();
            let has: std::collections::BTreeSet<&String> = workflows.chain(issues().map(|issue| &issue.status)).collect();
            let group = |status: String| Group { category: board.statuses.get(&status).copied(), key: status.clone(), title: status, stands: Stands::Status };
            board.status_order().into_iter().filter(|status| has.contains(status)).map(group).collect()
        }
        Grouping::Sprint => {
            let sprints = board.sprints.iter().chain(issues().map(|issue| &issue.sprint)).filter(|sprint| !sprint.is_none() && seen.insert(sprint.id.to_string()));
            let group = |sprint: &Sprint| Group { key: Grouping::Sprint.key(sprint.id), title: sprint.shown().into(), category: None, stands: Stands::Sprint(sprint.clone()) };
            sprints.map(group).chain([group(&Sprint::default())]).collect()
        }
        Grouping::Assignee => {
            let people = issues().map(|issue| &issue.assignee).filter(|person| !person.is_nobody() && seen.insert(person.id.clone()));
            let group = |person: &Person| Group { key: person.id.clone(), title: person.shown().into(), category: None, stands: Stands::Person(person.clone()) };
            people.map(group).chain([group(&Person::default())]).collect()
        }
        Grouping::None => vec![Group::default()],
    }
}

/// The one of `options` that `name` means: the one it is, or the only one it starts or is part of. Case
/// doesn't matter. `what` says what kind of thing they are, for when none or several fit.
pub fn pick(name: &str, options: &[String], what: &str) -> Result<String, String> {
    let name = name.trim().to_lowercase();
    let by = |fits: &dyn Fn(&str) -> bool| options.iter().filter(|option| fits(&option.to_lowercase())).cloned().collect::<Vec<_>>();
    let found = [by(&|option| option == name), by(&|option| option.starts_with(&name)), by(&|option| option.contains(&name))];
    match found.iter().find(|fits| !fits.is_empty()).map(Vec::as_slice) {
        Some([one]) => Ok(one.clone()),
        Some(several) => Err(format!("Several fit: {}", several.join(", "))),
        None => Err(format!("No {what} called {name}. There's {}", options.join(", "))),
    }
}

/// The issue key in text like "DEMO-12" or a Jira URL like https://x.atlassian.net/browse/DEMO-12.
pub fn parse_key(text: &str) -> Option<String> {
    let last = text.trim().trim_end_matches('/').rsplit(['/', '#', '=']).next()?.to_uppercase();
    let (project, number) = last.split_once('-')?;
    let named = project.starts_with(|c: char| c.is_ascii_alphabetic()) && project.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    (named && !number.is_empty() && number.chars().all(|c| c.is_ascii_digit())).then_some(last)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn issue(key: &str, status: &str, category: Category) -> Issue {
        Issue { key: key.into(), summary: format!("Summary of {key}"), status: status.into(), category, priority: "Medium".into(), ..Issue::default() }
    }

    fn ana() -> Person {
        Person { id: "a1".into(), name: "Ana Diaz".into(), avatar: String::new() }
    }

    #[test]
    fn a_change_back_to_what_jira_has_is_no_change() {
        let one = issue("A-1", "To Do", Category::Todo);
        let mut edits = Edits::new();
        stage(&mut edits, &one, |c| c.status = Some("Done".into()));
        stage(&mut edits, &one, |c| c.assignee = Some(ana()));
        assert_eq!(edits["A-1"], Change { status: Some("Done".into()), assignee: Some(ana()), ..Change::default() });
        stage(&mut edits, &one, |c| c.status = Some("To Do".into()));
        assert_eq!(edits["A-1"].status, None);
        stage(&mut edits, &one, |c| c.assignee = Some(Person::default()));
        assert!(edits.is_empty(), "nothing left to write");
    }

    #[test]
    fn an_issue_shows_as_it_will_be() {
        let one = issue("A-1", "To Do", Category::Todo);
        let statuses = BTreeMap::from([("Done".to_string(), Category::Done)]);
        let change = Change { status: Some("Done".into()), labels: ListEdit { add: vec!["infra".into()], remove: vec![] }, ..Change::default() };
        let now = applied(&one, Some(&change), &statuses);
        assert_eq!((now.status.as_str(), now.category, now.labels.as_slice(), now.priority.as_str()), ("Done", Category::Done, &["infra".to_string()][..], "Medium"));
        assert_eq!(applied(&one, None, &statuses), one);
    }

    #[test]
    fn plan_writes_each_issue_in_order_and_issues_side_by_side() {
        let mut edits = Edits::new();
        let (one, two) = (issue("A-1", "To Do", Category::Todo), issue("A-2", "To Do", Category::Todo));
        stage(&mut edits, &one, |c| {
            c.comments.push("moving this".into());
            c.status = Some("Done".into());
            c.priority = Some("High".into());
            c.labels = ListEdit { add: vec!["infra".into()], remove: vec![] };
        });
        stage(&mut edits, &two, |c| c.assignee = Some(ana()));
        let fields = Fields { priority: Some("High".into()), labels: ListEdit { add: vec!["infra".into()], remove: vec![] }, ..Fields::default() };
        let first = vec![Op::Fields { key: "A-1".into(), fields }, Op::Transition { key: "A-1".into(), to: "Done".into() }, Op::Comment { key: "A-1".into(), body: "moving this".into() }];
        assert_eq!(plan(&edits), [first, vec![Op::Assign { key: "A-2".into(), to: ana() }]]);
    }

    #[test]
    fn a_written_call_leaves_the_edits_and_changes_the_issue() {
        let mut board = Board::default();
        board.learn([issue("A-1", "To Do", Category::Todo), issue("A-2", "Done", Category::Done)]);
        let mut edits = Edits::new();
        stage(&mut edits, &board.issues["A-1"].clone(), |c| {
            c.status = Some("Done".into());
            c.comments = vec!["one".into(), "two".into()];
        });
        written(&mut board, &mut edits, &Op::Transition { key: "A-1".into(), to: "Done".into() });
        assert_eq!((board.issues["A-1"].status.as_str(), board.issues["A-1"].category), ("Done", Category::Done));
        written(&mut board, &mut edits, &Op::Comment { key: "A-1".into(), body: "one".into() });
        assert_eq!(edits["A-1"], Change { comments: vec!["two".into()], ..Change::default() });
        drop_op(&mut edits, &Op::Comment { key: "A-1".into(), body: "two".into() });
        assert!(edits.is_empty());
    }

    #[test]
    fn a_new_issue_is_made_first_then_what_the_making_cant_say() {
        let mut edits = Edits::new();
        assert_eq!(new_key(&edits), "+1");
        let new = NewIssue { project: "A".into(), kind: "Task".into(), summary: "Write it".into(), description: String::new(), view: "Mine".into() };
        edits.insert("+1".into(), Change { new: Some(new.clone()), ..Change::default() });
        assert_eq!(new_key(&edits), "+2");
        let start = ("To Do", Category::Todo);
        let base = fresh("+1", &new, start);
        stage(&mut edits, &base, |c| {
            c.status = Some("To Do".into());
            c.assignee = Some(ana());
            c.labels = list_edit(&c.labels, "infra", false);
            c.comments.push("first".into());
        });
        assert_eq!(edits["+1"].status, None, "the status it starts in is no move");
        let fields = Fields { labels: ListEdit { add: vec!["infra".into()], remove: vec![] }, ..Fields::default() };
        let create = Op::Create { key: "+1".into(), new: new.clone(), assignee: ana(), fields };
        assert_eq!(plan(&edits), [vec![create.clone(), Op::Comment { key: "+1".into(), body: "first".into() }]]);
        stage(&mut edits, &base, |c| c.status = Some("Done".into()));
        assert_eq!(plan(&edits)[0][1], Op::Transition { key: "+1".into(), to: "Done".into() });

        // Jira makes it as A-9: it's in the view, and the move and the comment are now about A-9.
        let mut board = Board::default();
        board.note_status("Done", Some(Category::Done));
        created(&mut board, &mut edits, &create, "A-9", "https://x/browse/A-9", start);
        let made = &board.issues["A-9"];
        assert_eq!((made.summary.as_str(), made.status.as_str(), &made.assignee, made.labels.as_slice(), made.url.as_str()), ("Write it", "To Do", &ana(), &["infra".to_string()][..], "https://x/browse/A-9"));
        assert_eq!(board.found["Mine"], ["A-9"]);
        assert_eq!(edits.keys().collect::<Vec<_>>(), ["A-9"]);
        assert_eq!(plan(&edits), [vec![Op::Transition { key: "A-9".into(), to: "Done".into() }, Op::Comment { key: "A-9".into(), body: "first".into() }]]);
        assert_eq!(Op::Comment { key: "+1".into(), body: "x".into() }.about("A-9"), Op::Comment { key: "A-9".into(), body: "x".into() });
        assert!(is_new("+1") && !is_new("A-9"));

        // Dropping the making from a plan drops the issue.
        let mut edits = Edits::from([("+1".to_string(), Change { new: Some(new), comments: vec!["x".into()], ..Change::default() })]);
        drop_op(&mut edits, &create);
        assert!(edits.is_empty());
    }

    #[test]
    fn a_views_jql_says_what_a_new_issue_needs_when_its_plain() {
        let got = presets("project = demo AND labels = triage AND statusCategory != Done and assignee = currentUser() AND sprint in openSprints() ORDER BY rank");
        assert_eq!(got, Presets { project: Some("DEMO".into()), labels: vec!["triage".into()], mine: true, open_sprint: true });
        assert_eq!(presets("labels in (\"needs triage\", other) AND project = \"OPS\""), Presets { project: Some("OPS".into()), labels: vec!["needs triage".into()], ..Presets::default() });
        assert_eq!(presets("labels != done AND project in (A, B) AND assignee != currentUser()"), Presets::default(), "only what an issue must have");
        assert_eq!(presets("project = A OR labels = x"), Presets::default(), "a filter with OR could mean anything");
        assert_eq!(presets("NOT labels = x AND project = A"), Presets::default());
        assert_eq!(presets(""), Presets::default());
    }

    #[test]
    fn lists_change_by_the_names_added_and_taken_away() {
        let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        let edit = list_edit(&ListEdit::default(), "+ops -bug infra", false);
        assert_eq!(edit, ListEdit { add: names(&["ops", "infra"]), remove: names(&["bug"]) });
        assert_eq!(list_edit(&edit, "-ops bug", false), ListEdit { add: names(&["infra", "bug"]), remove: names(&["ops"]) }, "the last word on a name wins");
        assert_eq!(list_edit(&ListEdit::default(), "Platform, -Old Thing", true), ListEdit { add: names(&["Platform"]), remove: names(&["Old Thing"]) });
        assert_eq!(list_edit(&edit, " , ", true), edit);
        // Jira's list keeps what you didn't touch, so a label someone else added meanwhile stays.
        assert_eq!(edit.applied(&names(&["infra", "bug", "theirs"])), ["infra", "theirs", "ops"]);
        assert_eq!(edit.shown("labels").as_deref(), Some("labels +ops +infra −bug"));
        assert_eq!(ListEdit::default().shown("labels"), None);
    }

    #[test]
    fn an_edit_jira_already_has_is_dropped() {
        let mut one = issue("A-1", "To Do", Category::Todo);
        one.labels = vec!["infra".into()];
        let mut edits = Edits::new();
        stage(&mut edits, &one, |c| {
            c.status = Some("Done".into());
            c.labels = list_edit(&c.labels, "infra ops -gone", false);
        });
        assert_eq!(edits["A-1"].labels, ListEdit { add: vec!["ops".into()], remove: vec![] }, "adding what's there and taking what isn't are no change");
        // Someone else moved it to Done and added the label first.
        one.status = "Done".into();
        one.labels.push("ops".into());
        prune(&mut edits, &BTreeMap::from([("A-1".to_string(), one)]));
        assert!(edits.is_empty());
    }

    #[test]
    fn edits_saved_as_whole_lists_still_read() {
        let old = r#"{"A-1":{"status":"Done","assignee":null,"sprint":null,"priority":null,"labels":["infra"],"components":null,"versions":null,"comments":["hi"]}}"#;
        let edits: Edits = serde_json::from_str(old).unwrap();
        assert_eq!(edits["A-1"], Change { status: Some("Done".into()), comments: vec!["hi".into()], ..Change::default() });
        let now: Edits = serde_json::from_str(&serde_json::to_string(&edits).unwrap()).unwrap();
        assert_eq!(now, edits);
    }

    #[test]
    fn filters_look_in_fields_or_in_the_key_and_summary() {
        let mut one = issue("DEMO-7", "In Progress", Category::Doing);
        one.assignee = ana();
        one.labels = vec!["Infra".into()];
        let me = ana();
        let fits = |filter: &str| narrows(filter, &one, &me);
        assert!(fits("") && fits("assignee:me") && fits("assignee:ana label:inf") && fits("demo-7") && fits("summary status:progress"));
        assert!(!fits("assignee:none") && !fits("label:ops") && !fits("summary missing"));
    }

    #[test]
    fn a_name_can_be_cut_short_when_only_one_fits() {
        let statuses = ["To Do".to_string(), "In Progress".to_string(), "In Review".to_string(), "Done".to_string()];
        assert_eq!(pick(" done ", &statuses, "status"), Ok("Done".into()));
        assert_eq!(pick("to", &statuses, "status"), Ok("To Do".into()));
        assert_eq!(pick("rev", &statuses, "status"), Ok("In Review".into()), "part of a name");
        assert_eq!(pick("in", &statuses, "status"), Err("Several fit: In Progress, In Review".into()));
        assert!(pick("blocked", &statuses, "status").unwrap_err().starts_with("No status called blocked"));
    }

    #[test]
    fn reads_issue_keys_and_urls() {
        assert_eq!(parse_key("demo-12"), Some("DEMO-12".into()));
        assert_eq!(parse_key("https://x.atlassian.net/browse/DEMO-12"), Some("DEMO-12".into()));
        assert_eq!(parse_key("#A1_B-3"), Some("A1_B-3".into()));
        assert_eq!(parse_key("fix it"), None);
        assert_eq!(parse_key("12-12"), None);
    }

    #[test]
    fn statuses_go_in_board_order_then_as_jira_lists_them() {
        let mut board = Board::default();
        board.learn([issue("A-1", "Shipped", Category::Done), issue("A-2", "Review", Category::Doing), issue("A-3", "Backlog", Category::Todo), issue("A-4", "Building", Category::Doing)]);
        assert_eq!(board.status_order(), ["Backlog", "Review", "Building", "Shipped"]);
        board.note_status("Blocked", None);
        board.note_status("Review", None);
        assert_eq!(board.status_order(), ["Backlog", "Review", "Building", "Blocked", "Shipped"], "a status of no known kind is in progress");
    }

    #[test]
    fn a_view_has_a_group_for_every_status_sprint_or_assignee() {
        let mut board = Board::default();
        let sprint = |id: u64, name: &str| Sprint { id, name: name.into(), board: 7 };
        let mut one = issue("A-1", "To Do", Category::Todo);
        one.assignee = ana();
        let mut two = issue("A-2", "Done", Category::Done);
        two.sprint = sprint(3, "Sprint 3");
        board.learn([one, two, issue("B-1", "Parked", Category::Todo)]);
        board.note_status("In Progress", Some(Category::Doing));
        board.workflow.insert("A".into(), vec!["To Do".into(), "In Progress".into(), "Done".into()]);
        board.sprints = vec![sprint(4, "Sprint 4")];
        let keys = ["A-1".to_string(), "A-2".to_string()];
        let titles = |grouping| groups(grouping, &board, &keys, &board.issues).into_iter().map(|group| group.title).collect::<Vec<_>>();
        assert_eq!(titles(Grouping::Status), ["To Do", "In Progress", "Done"], "the workflow's statuses, not another project's");
        assert_eq!(titles(Grouping::Sprint), ["Sprint 4", "Sprint 3", "No sprint"]);
        assert_eq!(titles(Grouping::Assignee), ["Ana Diaz", "Unassigned"]);
        assert_eq!(titles(Grouping::None), [""]);
        // Someone only your own staged edit gives an issue to has a group too, which carries who they are.
        let zed = Person { id: "z9".into(), name: "Zed".into(), avatar: String::new() };
        let mut shown = board.issues.clone();
        shown.get_mut("A-2").unwrap().assignee = zed.clone();
        let people = groups(Grouping::Assignee, &board, &keys, &shown);
        assert_eq!(people.iter().map(|group| &group.stands).collect::<Vec<_>>(), [&Stands::Person(ana()), &Stands::Person(zed), &Stands::Person(Person::default())]);
        assert_eq!(groups(Grouping::Sprint, &board, &keys, &shown)[1].stands, Stands::Sprint(sprint(3, "Sprint 3")));
        let two = &board.issues["A-2"];
        assert_eq!((Grouping::Status.of(two), Grouping::Sprint.of(two), Grouping::Assignee.of(two)), ("Done".into(), "3".into(), String::new()));
        assert_eq!(project_of("DEMO-12"), "DEMO");
    }
}
