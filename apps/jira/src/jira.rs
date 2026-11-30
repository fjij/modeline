//! Jira Cloud's REST API, version 3: the paths to call, the bodies to send, and what comes back. Pure.

use serde_json::{json, Value};

use crate::adf;
use crate::model::{Category, Comment, Detail, FieldIds, Fields, Issue, Kind, ListEdit, Meta, Named, NewIssue, Person, Rich, Set, Sprint, Transition, Value as Held};

/// The fields a row or card shows, besides the site's own for sprints and story points. An open issue also
/// asks for `description` and `comment`.
const FIELDS: &[&str] = &["summary", "status", "assignee", "reporter", "priority", "labels", "components", "fixVersions", "issuetype", "parent", "created", "updated"];
/// How many issues one page of a search holds, and how many pages a view reads at most.
const PAGE: usize = 100;
pub const MAX_PAGES: usize = 5;

pub const MYSELF: &str = "/rest/api/3/myself";
pub const PRIORITIES: &str = "/rest/api/3/priority/search";
/// The JQL search. The older /rest/api/3/search is being removed.
pub const SEARCH: &str = "/rest/api/3/search/jql";

/// Every field: what kind each is says which hold sprints and story points.
pub const ALL_FIELDS: &str = "/rest/api/3/field";

/// The site's fields for sprints and story points, from the list of all its fields.
pub fn field_ids(text_: &str) -> FieldIds {
    let value: Value = serde_json::from_str(text_).unwrap_or_default();
    let fields = || value.as_array().into_iter().flatten();
    let kind = |field: &Value| text(&field["schema"]["custom"]);
    let sprint = fields().find(|field| kind(field).ends_with(":gh-sprint")).map(|field| text(&field["id"])).unwrap_or_default();
    let points = |field: &&Value| kind(field).ends_with(":jsw-story-points") || ["Story Points", "Story point estimate"].contains(&field["name"].as_str().unwrap_or_default());
    FieldIds { sprint, points: fields().filter(points).map(|field| text(&field["id"])).collect() }
}

/// The fields to ask for with each issue.
fn fields(ids: &FieldIds) -> Vec<&str> {
    FIELDS.iter().copied().chain([ids.sprint.as_str()]).chain(ids.points.iter().map(String::as_str)).filter(|id| !id.is_empty()).collect()
}

/// The search for `jql`: its first page, or the one after `next`.
pub fn search_body(jql: &str, next: Option<&str>, ids: &FieldIds) -> String {
    let mut body = json!({ "jql": jql, "fields": fields(ids), "maxResults": PAGE });
    if let Some(token) = next {
        body["nextPageToken"] = json!(token);
    }
    body.to_string()
}

/// A page of a search: its issues, and the token for the page after it, if there's one.
pub fn found(text: &str, ids: &FieldIds) -> Result<(Vec<Issue>, Option<String>), String> {
    let page: Value = serde_json::from_str(text).map_err(|e| format!("bad search answer: {e}"))?;
    let issues = page["issues"].as_array().ok_or("a search answer with no issues")?;
    let next = page["nextPageToken"].as_str().filter(|_| page["isLast"] != true);
    Ok((issues.iter().filter_map(|value| issue(value, ids)).collect(), next.map(str::to_string)))
}

/// An open issue, with every field: which ones can be set isn't known until Jira says.
pub fn issue_path(key: &str) -> String {
    format!("/rest/api/3/issue/{key}?fields=*all")
}

/// The fields of an issue that can be set, and how.
pub fn editmeta_path(key: &str) -> String {
    format!("/rest/api/3/issue/{key}/editmeta")
}

/// A comment of an issue, to change or delete.
pub fn comment_edit_path(key: &str, id: &str) -> String {
    format!("/rest/api/3/issue/{key}/comment/{id}")
}

/// The fields with commands of their own, which the general way of setting a field leaves alone, and the
/// ones that aren't set by giving a value.
const OWN: &[&str] = &["summary", "description", "status", "assignee", "priority", "labels", "components", "fixVersions", "comment", "issuelinks", "attachment", "timetracking", "worklog"];
/// The usual details' rows that are set the general way: the rest of the fields get rows of their own.
const ROWS: &[&str] = &["reporter", "parent"];

/// The fields Jira lets be set on an issue, from its edit metadata, by name. Only the kinds the app can
/// write are here.
pub fn meta(text_: &str, ids: &FieldIds) -> Vec<Meta> {
    let value: Value = serde_json::from_str(text_).unwrap_or_default();
    let field = |(id, field): (&String, &Value)| {
        let schema = &field["schema"];
        let (kind, items, custom) = (text(&schema["type"]), text(&schema["items"]), text(&schema["custom"]));
        let kind = match (kind.as_str(), items.as_str()) {
            ("string", _) if custom.ends_with(":textarea") || id == "environment" => Kind::Rich,
            ("string", _) => Kind::Text,
            ("number", _) => Kind::Number,
            ("date", _) => Kind::Date,
            ("datetime", _) => Kind::DateTime,
            ("option" | "issuetype" | "version" | "component", _) => Kind::Choice,
            ("array", "option" | "version" | "component") => Kind::Choices,
            ("user", _) => Kind::User,
            ("array", "user") => Kind::Users,
            ("array", "string") => Kind::Words,
            ("issuelink", _) if id == "parent" => Kind::Issue,
            _ => return None,
        };
        let sets = field["operations"].as_array().into_iter().flatten().any(|op| op == "set");
        let own = OWN.contains(&id.as_str()) || *id == ids.sprint;
        let named = |value: &Value| Named { id: text(&value["id"]), name: [&value["value"], &value["name"]].into_iter().find_map(|name| name.as_str()).unwrap_or_default().to_string() };
        let allowed = field["allowedValues"].as_array().into_iter().flatten().map(named).collect();
        let extra = !ROWS.contains(&id.as_str()) && !ids.points.contains(id);
        (sets && !own).then(|| Meta { id: id.clone(), name: text(&field["name"]), kind, allowed, extra })
    };
    let mut found: Vec<Meta> = value["fields"].as_object().into_iter().flatten().filter_map(field).collect();
    found.sort_by_key(|meta| meta.name.to_lowercase());
    found
}

/// What each of `meta`'s fields holds, in an issue as a get returns it.
pub fn values(text_: &str, meta: &[Meta]) -> std::collections::BTreeMap<String, Held> {
    let value: Value = serde_json::from_str(text_).unwrap_or_default();
    let named = |value: &Value| Named {
        id: [&value["accountId"], &value["id"], &value["key"]].into_iter().find_map(|id| id.as_str()).unwrap_or_default().to_string(),
        name: [&value["displayName"], &value["value"], &value["name"], &value["key"]].into_iter().find_map(|name| name.as_str()).unwrap_or_default().to_string(),
    };
    let held = |meta: &Meta| {
        let has = &value["fields"][&meta.id];
        let held = match meta.kind {
            _ if has.is_null() => Held::None,
            Kind::Text | Kind::Date | Kind::DateTime => Held::Text(text(has)),
            Kind::Rich => Held::Rich(Rich::of(has)),
            Kind::Number => has.as_f64().map_or(Held::None, Held::Number),
            Kind::Choice | Kind::User => Held::One(named(has)),
            Kind::Choices | Kind::Users => Held::Many(has.as_array().into_iter().flatten().map(named).collect()),
            Kind::Words => Held::Words(has.as_array().into_iter().flatten().map(text).collect()),
            Kind::Issue => Held::Text(text(&has["key"])),
        };
        (meta.id.clone(), held)
    };
    meta.iter().map(held).collect()
}

/// A field's new value as Jira takes it.
fn wire(set: &Set) -> Result<Value, String> {
    let id = |named: &Named| if matches!(set.kind, Kind::User | Kind::Users) { json!({ "accountId": named.id }) } else { json!({ "id": named.id }) };
    Ok(match &set.to {
        Held::None => Value::Null,
        Held::Text(key) if set.kind == Kind::Issue => json!({ "key": key }),
        Held::Text(text) => json!(text),
        Held::Number(number) => json!(number),
        Held::One(named) => id(named),
        Held::Many(many) => json!(many.iter().map(id).collect::<Vec<_>>()),
        Held::Words(words) => json!(words),
        Held::Rich(rich) if rich.markdown.trim().is_empty() => Value::Null,
        Held::Rich(rich) => rich.doc()?,
    })
}

/// The statuses a project's workflows have, for each of its issue types.
pub fn project_statuses_path(project: &str) -> String {
    format!("/rest/api/3/project/{project}/statuses")
}

/// A project's statuses, each once, in the order Jira lists them, with its kind if Jira says it.
pub fn project_statuses(text_: &str) -> Vec<(String, Option<Category>)> {
    let value: Value = serde_json::from_str(text_).unwrap_or_default();
    let mut statuses: Vec<(String, Option<Category>)> = Vec::new();
    for status in value.as_array().into_iter().flatten().flat_map(|kind| kind["statuses"].as_array().into_iter().flatten()) {
        if !statuses.iter().any(|(name, _)| name == status["name"].as_str().unwrap_or_default()) {
            statuses.push((text(&status["name"]), status["statusCategory"]["key"].as_str().map(|_| category(status))));
        }
    }
    statuses
}

/// The open sprints of a Jira board, from Jira Software's own API.
pub fn board_sprints_path(board: u64) -> String {
    format!("/rest/agile/1.0/board/{board}/sprint?state=active,future&maxResults=50")
}

/// A board's open sprints: the active ones, then the ones to come.
pub fn sprints(text_: &str) -> Vec<Sprint> {
    let value: Value = serde_json::from_str(text_).unwrap_or_default();
    let all = || value["values"].as_array().into_iter().flatten();
    let in_state = |state: &'static str| all().filter(move |sprint| sprint["state"] == state).filter_map(sprint);
    in_state("active").chain(in_state("future")).collect()
}

/// Where to send an issue to put it in a sprint, or with no sprint, back in the backlog.
pub fn sprint_path(to: &Sprint) -> String {
    if to.is_none() { "/rest/agile/1.0/backlog/issue".into() } else { format!("/rest/agile/1.0/sprint/{}/issue", to.id) }
}

pub fn sprint_body(key: &str) -> String {
    json!({ "issues": [key] }).to_string()
}

pub fn transitions_path(key: &str) -> String {
    format!("/rest/api/3/issue/{key}/transitions")
}

pub fn assign_path(key: &str) -> String {
    format!("/rest/api/3/issue/{key}/assignee")
}

pub fn comment_path(key: &str) -> String {
    format!("/rest/api/3/issue/{key}/comment")
}

pub fn edit_path(key: &str) -> String {
    format!("/rest/api/3/issue/{key}")
}

/// Where issues are made.
pub const CREATE: &str = "/rest/api/3/issue";

/// The types of issue a project can have made in it.
pub fn types_path(project: &str) -> String {
    format!("/rest/api/3/issue/createmeta/{project}/issuetypes")
}

/// A project's issue types by name, leaving out sub-tasks, which need a parent.
pub fn types(text_: &str) -> Vec<String> {
    let value: Value = serde_json::from_str(text_).unwrap_or_default();
    value["issueTypes"].as_array().into_iter().flatten().filter(|kind| kind["subtask"] != true).map(|kind| text(&kind["name"])).collect()
}

/// The call that makes `new`, for `assignee` if anyone, with what `fields` add. Lists are whole here: a new
/// issue has nothing in them yet.
pub fn create_body(new: &NewIssue, assignee: &Person, fields: &Fields) -> String {
    let named = |names: &[String]| names.iter().map(|name| json!({ "name": name })).collect::<Vec<_>>();
    let mut set = serde_json::Map::new();
    set.insert("project".into(), json!({ "key": new.project }));
    set.insert("issuetype".into(), json!({ "name": new.kind }));
    set.insert("summary".into(), json!(new.summary));
    if !new.description.trim().is_empty() {
        set.insert("description".into(), adf::from_text(&new.description));
    }
    if !assignee.is_nobody() {
        set.insert("assignee".into(), json!({ "id": assignee.id }));
    }
    if let Some(priority) = &fields.priority {
        set.insert("priority".into(), json!({ "name": priority }));
    }
    if !fields.labels.add.is_empty() {
        set.insert("labels".into(), json!(fields.labels.add));
    }
    if !fields.components.add.is_empty() {
        set.insert("components".into(), json!(named(&fields.components.add)));
    }
    if !fields.versions.add.is_empty() {
        set.insert("fixVersions".into(), json!(named(&fields.versions.add)));
    }
    json!({ "fields": set }).to_string()
}

/// The key Jira gave an issue it made, and its page's address.
pub fn created(text_: &str) -> Result<(String, String), String> {
    let value: Value = serde_json::from_str(text_).map_err(|e| format!("bad answer: {e}"))?;
    let key = value["key"].as_str().ok_or("Jira made the issue but didn't say its key")?;
    let site = value["self"].as_str().and_then(|url| url.split("/rest/").next()).unwrap_or_default();
    Ok((key.to_string(), format!("{site}/browse/{key}")))
}

/// The sprints of a board that are running now, by id.
pub fn active_sprints(text_: &str) -> Vec<u64> {
    let value: Value = serde_json::from_str(text_).unwrap_or_default();
    value["values"].as_array().into_iter().flatten().filter(|sprint| sprint["state"] == "active").filter_map(|sprint| sprint["id"].as_u64()).collect()
}

/// The people that issue `key` can go to whose names fit `word`.
pub fn people_path(key: &str, word: &str) -> String {
    let word: String = word.bytes().map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") }).collect();
    format!("/rest/api/3/user/assignable/search?issueKey={key}&maxResults=20&query={word}")
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn names(list: &Value) -> Vec<String> {
    list.as_array().into_iter().flatten().map(|item| text(&item["name"])).collect()
}

pub fn person(user: &Value) -> Person {
    Person { id: text(&user["accountId"]), name: text(&user["displayName"]), avatar: text(&user["avatarUrls"]["48x48"]) }
}

fn category(status: &Value) -> Category {
    match status["statusCategory"]["key"].as_str() {
        Some("new") => Category::Todo,
        Some("done") => Category::Done,
        _ => Category::Doing,
    }
}

fn sprint(value: &Value) -> Option<Sprint> {
    let board = value["boardId"].as_u64().or(value["originBoardId"].as_u64()).unwrap_or_default();
    Some(Sprint { id: value["id"].as_u64()?, name: text(&value["name"]), board })
}

/// An issue as a search or a get returns it.
fn issue(value: &Value, ids: &FieldIds) -> Option<Issue> {
    let key = value["key"].as_str()?.to_string();
    let fields = &value["fields"];
    // Its page is on the site its API address names.
    let site = value["self"].as_str().and_then(|url| url.split("/rest/").next()).unwrap_or_default();
    let parent = &fields["parent"];
    // Of the sprints it's been in, the one that's open: the active one, or else one to come.
    let sprints = || fields[&ids.sprint].as_array().into_iter().flatten();
    let open = |state: &str| sprints().find(|sprint| sprint["state"] == state).and_then(sprint);
    Some(Issue {
        url: format!("{site}/browse/{key}"),
        summary: text(&fields["summary"]),
        kind: text(&fields["issuetype"]["name"]),
        status: text(&fields["status"]["name"]),
        category: category(&fields["status"]),
        assignee: person(&fields["assignee"]),
        reporter: person(&fields["reporter"]),
        priority: text(&fields["priority"]["name"]),
        labels: fields["labels"].as_array().into_iter().flatten().map(text).collect(),
        components: names(&fields["components"]),
        versions: names(&fields["fixVersions"]),
        parent: parent["key"].as_str().map(|key| format!("{key} {}", text(&parent["fields"]["summary"]))).unwrap_or_default(),
        sprint: open("active").or_else(|| open("future")).unwrap_or_default(),
        points: ids.points.iter().find_map(|id| fields[id].as_f64()),
        created: text(&fields["created"]),
        updated: text(&fields["updated"]),
        key,
    })
}

/// An open issue: its row, and its description and comments as markdown.
pub fn detail(text_: &str, ids: &FieldIds) -> Result<(Issue, Detail), String> {
    let value: Value = serde_json::from_str(text_).map_err(|e| format!("bad issue: {e}"))?;
    let row = issue(&value, ids).ok_or("an issue with no key")?;
    let fields = &value["fields"];
    let comment = |c: &Value| Comment { id: text(&c["id"]), author: person(&c["author"]), at: text(&c["created"]), body: adf::to_markdown(&c["body"]), doc: c["body"].clone() };
    let comments = fields["comment"]["comments"].as_array().into_iter().flatten().map(comment).collect();
    Ok((row, Detail { description: adf::to_markdown(&fields["description"]), doc: fields["description"].clone(), comments, ..Detail::default() }))
}

/// The statuses an issue can move to.
pub fn transitions(text_: &str) -> Vec<Transition> {
    let value: Value = serde_json::from_str(text_).unwrap_or_default();
    let transition = |t: &Value| Transition { id: text(&t["id"]), to: text(&t["to"]["name"]), category: category(&t["to"]) };
    value["transitions"].as_array().into_iter().flatten().map(transition).collect()
}

pub fn people(text_: &str) -> Vec<Person> {
    let value: Value = serde_json::from_str(text_).unwrap_or_default();
    value.as_array().into_iter().flatten().map(person).collect()
}

pub fn me(text_: &str) -> Result<Person, String> {
    let value: Value = serde_json::from_str(text_).map_err(|e| format!("bad answer: {e}"))?;
    Some(person(&value)).filter(|me| !me.is_nobody()).ok_or("Jira didn't say who you are".into())
}

pub fn priorities(text_: &str) -> Vec<String> {
    let value: Value = serde_json::from_str(text_).unwrap_or_default();
    names(&value["values"])
}

/// What Jira's error answer says, in a line.
pub fn error(text_: &str) -> Option<String> {
    let value: Value = serde_json::from_str(text_).ok()?;
    let messages = value["errorMessages"].as_array().into_iter().flatten().map(text);
    let fields = value["errors"].as_object().into_iter().flatten().map(|(field, why)| format!("{field}: {}", text(why)));
    Some(messages.chain(fields).collect::<Vec<_>>().join("; ")).filter(|line| !line.is_empty())
}

/// The edit that sets fields, and adds to and takes from the lists of names. Lists go as operations, not
/// as whole lists, so names added in Jira meanwhile are left alone. Says why if text can't be written.
pub fn fields_body(fields: &Fields) -> Result<String, String> {
    let ops = |edit: &ListEdit, value: &dyn Fn(&String) -> Value| -> Vec<Value> {
        edit.add.iter().map(|name| json!({ "add": value(name) })).chain(edit.remove.iter().map(|name| json!({ "remove": value(name) }))).collect()
    };
    let (plain, named) = (|name: &String| json!(name), |name: &String| json!({ "name": name }));
    let lists = [("labels", ops(&fields.labels, &plain)), ("components", ops(&fields.components, &named)), ("fixVersions", ops(&fields.versions, &named))];
    let update: serde_json::Map<String, Value> = lists.into_iter().filter(|(_, ops)| !ops.is_empty()).map(|(field, ops)| (field.to_string(), json!(ops))).collect();
    let mut set: serde_json::Map<String, Value> = fields.priority.iter().map(|priority| ("priority".to_string(), json!({ "name": priority }))).collect();
    if let Some(summary) = &fields.summary {
        set.insert("summary".into(), json!(summary));
    }
    if let Some(description) = &fields.description {
        set.insert("description".into(), if description.markdown.trim().is_empty() { Value::Null } else { description.doc()? });
    }
    for (id, field) in &fields.set {
        set.insert(id.clone(), wire(field)?);
    }
    let mut body = serde_json::Map::new();
    if !set.is_empty() {
        body.insert("fields".into(), json!(set));
    }
    if !update.is_empty() {
        body.insert("update".into(), json!(update));
    }
    Ok(json!(body).to_string())
}

/// A comment's new text.
pub fn comment_edit_body(body: &Rich) -> Result<String, String> {
    Ok(json!({ "body": body.doc()? }).to_string())
}

/// Nobody unassigns.
pub fn assign_body(to: &Person) -> String {
    json!({ "accountId": if to.is_nobody() { Value::Null } else { json!(to.id) } }).to_string()
}

pub fn transition_body(id: &str) -> String {
    json!({ "transition": { "id": id } }).to_string()
}

pub fn comment_body(body: &str) -> String {
    json!({ "body": adf::from_text(body) }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ISSUE: &str = r#"{"key":"DEMO-7","self":"https://x.atlassian.net/rest/api/3/issue/10007","fields":{
        "summary":"Fix the uploader","issuetype":{"name":"Bug"},"status":{"name":"In Review","statusCategory":{"key":"indeterminate"}},
        "assignee":{"accountId":"a1","displayName":"Ana Diaz","avatarUrls":{"48x48":"https://a/ana.png"}},"reporter":null,
        "priority":{"name":"High"},"labels":["infra"],"components":[{"name":"Uploader"}],"fixVersions":[{"name":"1.2"}],
        "customfield_10020":[{"id":3,"name":"Sprint 3","state":"closed","boardId":7},{"id":4,"name":"Sprint 4","state":"active","boardId":7}],"customfield_10016":5.0,
        "parent":{"key":"DEMO-1","fields":{"summary":"Uploads"}},"created":"2026-11-01T10:00:00.000+0000","updated":"2026-11-20T10:00:00.000+0000",
        "description":{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"It drops files."}]}]},
        "comment":{"comments":[{"author":{"accountId":"b2","displayName":"Bo"},"created":"2026-11-02T10:00:00.000+0000",
            "body":{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"On it."}]}]}}]}}}"#;

    fn ids() -> FieldIds {
        FieldIds { sprint: "customfield_10020".into(), points: vec!["customfield_10026".into(), "customfield_10016".into()] }
    }

    #[test]
    fn finds_the_sites_own_fields_by_their_kind() {
        let fields = r#"[{"id":"summary","name":"Summary","schema":{"system":"summary"}},
            {"id":"customfield_10020","name":"Sprint","schema":{"custom":"com.pyxis.greenhopper.jira:gh-sprint"}},
            {"id":"customfield_10026","name":"Story Points","schema":{"custom":"com.atlassian.jira.plugin.system.customfieldtypes:float"}},
            {"id":"customfield_10016","name":"Story point estimate","schema":{"custom":"com.pyxis.greenhopper.jira:jsw-story-points"}}]"#;
        assert_eq!(field_ids(fields), ids());
        assert_eq!(field_ids("[]"), FieldIds::default());
        assert!(search_body("x", None, &ids()).contains("customfield_10020") && !search_body("x", None, &FieldIds::default()).contains(r#""""#));
    }

    #[test]
    fn reads_workflow_statuses_and_open_sprints() {
        let statuses = r#"[{"name":"Task","statuses":[{"name":"To Do","statusCategory":{"key":"new"}},{"name":"Done","statusCategory":{"key":"done"}}]},
            {"name":"Bug","statuses":[{"name":"To Do","statusCategory":{"key":"new"}},{"name":"Blocked"}]}]"#;
        assert_eq!(project_statuses(statuses), [("To Do".into(), Some(Category::Todo)), ("Done".into(), Some(Category::Done)), ("Blocked".into(), None)]);
        let listed = r#"{"values":[{"id":5,"name":"Sprint 5","state":"future","originBoardId":7},{"id":3,"state":"closed","name":"Sprint 3"},{"id":4,"name":"Sprint 4","state":"active","originBoardId":7}]}"#;
        assert_eq!(sprints(listed), [Sprint { id: 4, name: "Sprint 4".into(), board: 7 }, Sprint { id: 5, name: "Sprint 5".into(), board: 7 }]);
        assert_eq!(sprint_path(&Sprint { id: 4, ..Sprint::default() }), "/rest/agile/1.0/sprint/4/issue");
        assert_eq!((sprint_path(&Sprint::default()).as_str(), sprint_body("A-1").as_str()), ("/rest/agile/1.0/backlog/issue", r#"{"issues":["A-1"]}"#));
    }

    #[test]
    fn reads_a_page_of_a_search() {
        let page = format!(r#"{{"issues":[{ISSUE}],"nextPageToken":"t2","isLast":false}}"#);
        let (issues, next) = found(&page, &ids()).unwrap();
        assert_eq!(next.as_deref(), Some("t2"));
        let issue = &issues[0];
        assert_eq!((issue.key.as_str(), issue.status.as_str(), issue.category, issue.kind.as_str()), ("DEMO-7", "In Review", Category::Doing, "Bug"));
        assert_eq!((issue.assignee.name.as_str(), issue.reporter.is_nobody(), issue.priority.as_str()), ("Ana Diaz", true, "High"));
        assert_eq!((issue.labels.as_slice(), issue.components.as_slice(), issue.versions.as_slice()), (&["infra".to_string()][..], &["Uploader".to_string()][..], &["1.2".to_string()][..]));
        assert_eq!((issue.parent.as_str(), issue.url.as_str()), ("DEMO-1 Uploads", "https://x.atlassian.net/browse/DEMO-7"));
        assert_eq!((&issue.sprint, issue.points), (&Sprint { id: 4, name: "Sprint 4".into(), board: 7 }, Some(5.0)), "the open sprint, not the closed one");
        assert_eq!(found(r#"{"issues":[],"nextPageToken":"t3","isLast":true}"#, &ids()).unwrap().1, None, "the last page has no next");
        assert!(found(r#"{"errorMessages":["bad"]}"#, &ids()).is_err());
    }

    #[test]
    fn reads_an_open_issue_and_where_it_can_go() {
        let (issue, detail) = detail(ISSUE, &ids()).unwrap();
        assert_eq!(issue.key, "DEMO-7");
        assert_eq!(detail.description, "It drops files.");
        assert_eq!((detail.comments[0].author.name.as_str(), detail.comments[0].body.as_str()), ("Bo", "On it."));
        let to = transitions(r#"{"transitions":[{"id":"31","name":"Ship","to":{"name":"Done","statusCategory":{"key":"done"}}}]}"#);
        assert_eq!(to, [Transition { id: "31".into(), to: "Done".into(), category: Category::Done }]);
    }

    #[test]
    fn searches_ask_for_the_next_page_by_token() {
        let body: Value = serde_json::from_str(&search_body("project = A", Some("t2"), &ids())).unwrap();
        assert_eq!((body["jql"].as_str(), body["nextPageToken"].as_str(), body["maxResults"].as_u64()), (Some("project = A"), Some("t2"), Some(100)));
        assert!(serde_json::from_str::<Value>(&search_body("x", None, &ids())).unwrap().get("nextPageToken").is_none());
    }

    #[test]
    fn writes_say_only_what_changed() {
        let labels = ListEdit { add: vec!["urgent".into()], remove: vec!["infra".into()] };
        let fields = Fields { priority: Some("High".into()), labels, components: ListEdit { add: vec!["Uploader".into()], remove: vec![] }, ..Fields::default() };
        assert_eq!(fields_body(&fields).unwrap(), r#"{"fields":{"priority":{"name":"High"}},"update":{"components":[{"add":{"name":"Uploader"}}],"labels":[{"add":"urgent"},{"remove":"infra"}]}}"#);
        assert_eq!(fields_body(&Fields { versions: ListEdit { add: vec![], remove: vec!["1.2".into()] }, ..Fields::default() }).unwrap(), r#"{"update":{"fixVersions":[{"remove":{"name":"1.2"}}]}}"#);
        assert_eq!(assign_body(&Person::default()), r#"{"accountId":null}"#);
        assert_eq!(assign_body(&Person { id: "a1".into(), ..Person::default() }), r#"{"accountId":"a1"}"#);
        assert_eq!(transition_body("31"), r#"{"transition":{"id":"31"}}"#);
        assert!(comment_body("hi").contains(r#""type":"doc""#));
    }

    #[test]
    fn makes_an_issue_with_what_one_call_can_say() {
        let new = NewIssue { project: "DEMO".into(), kind: "Task".into(), summary: "Write it".into(), description: "Why.\n\nHow.".into(), view: "Mine".into() };
        let fields = Fields { priority: Some("High".into()), labels: ListEdit { add: vec!["infra".into()], remove: vec![] }, ..Fields::default() };
        let body: Value = serde_json::from_str(&create_body(&new, &Person { id: "a1".into(), ..Person::default() }, &fields)).unwrap();
        let set = &body["fields"];
        assert_eq!((set["project"]["key"].as_str(), set["issuetype"]["name"].as_str(), set["summary"].as_str()), (Some("DEMO"), Some("Task"), Some("Write it")));
        assert_eq!((set["assignee"]["id"].as_str(), set["priority"]["name"].as_str(), &set["labels"]), (Some("a1"), Some("High"), &json!(["infra"])));
        assert_eq!(set["description"]["content"].as_array().unwrap().len(), 2, "a paragraph for each");
        let bare: Value = serde_json::from_str(&create_body(&NewIssue { description: String::new(), ..new }, &Person::default(), &Fields::default())).unwrap();
        assert_eq!(bare["fields"].as_object().unwrap().keys().collect::<Vec<_>>(), ["issuetype", "project", "summary"], "nothing is sent that wasn't set");
        assert_eq!(created(r#"{"id":"10000","key":"DEMO-24","self":"https://x.atlassian.net/rest/api/3/issue/10000"}"#).unwrap(), ("DEMO-24".to_string(), "https://x.atlassian.net/browse/DEMO-24".to_string()));
        assert!(created(r#"{"errorMessages":["no"]}"#).is_err());
        assert_eq!(types(r#"{"issueTypes":[{"name":"Bug","subtask":false},{"name":"Sub-task","subtask":true},{"name":"Task","subtask":false}]}"#), ["Bug", "Task"]);
        assert_eq!(active_sprints(r#"{"values":[{"id":3,"state":"closed"},{"id":4,"state":"active"},{"id":5,"state":"future"}]}"#), [4]);
    }

    #[test]
    fn errors_read_as_a_line() {
        assert_eq!(error(r#"{"errorMessages":["Issue does not exist"],"errors":{"priority":"Not valid"}}"#).as_deref(), Some("Issue does not exist; priority: Not valid"));
        assert_eq!(error("<html>"), None);
    }

    #[test]
    fn edit_metadata_says_which_fields_can_be_set_and_how() {
        let text = r#"{"fields":{
            "summary":{"name":"Summary","operations":["set"],"schema":{"type":"string","system":"summary"}},
            "duedate":{"name":"Due date","operations":["set"],"schema":{"type":"date","system":"duedate"}},
            "reporter":{"name":"Reporter","operations":["set"],"schema":{"type":"user","system":"reporter"}},
            "customfield_10016":{"name":"Story point estimate","operations":["set"],"schema":{"type":"number","custom":"x:jsw-story-points"}},
            "customfield_10030":{"name":"Team","operations":["set"],"schema":{"type":"option","custom":"x:select"},"allowedValues":[{"id":"501","value":"Platform"}]},
            "customfield_10033":{"name":"Release notes","operations":["set"],"schema":{"type":"string","custom":"x:textarea"}},
            "customfield_10040":{"name":"Rank","operations":[],"schema":{"type":"any","custom":"x:rank"}},
            "customfield_10041":{"name":"Seen","operations":[],"schema":{"type":"date","custom":"x:date"}},
            "attachment":{"name":"Attachment","operations":["set"],"schema":{"type":"array","items":"attachment"}}}}"#;
        let ids = FieldIds { sprint: "customfield_10020".into(), points: vec!["customfield_10016".into()] };
        let found = meta(text, &ids);
        let shape: Vec<(&str, Kind, bool)> = found.iter().map(|meta| (meta.name.as_str(), meta.kind, meta.extra)).collect();
        assert_eq!(shape, [("Due date", Kind::Date, true), ("Release notes", Kind::Rich, true), ("Reporter", Kind::User, false), ("Story point estimate", Kind::Number, false), ("Team", Kind::Choice, true)]);
        assert_eq!(found[4].allowed, [Named { id: "501".into(), name: "Platform".into() }]);
        let issue = r#"{"fields":{"duedate":"2026-12-01","reporter":{"accountId":"a1","displayName":"Ana Diaz"},"customfield_10016":5.0,"customfield_10030":{"id":"501","value":"Platform"},"customfield_10033":null}}"#;
        let held = values(issue, &found);
        assert_eq!([held["duedate"].shown(), held["reporter"].shown(), held["customfield_10016"].shown(), held["customfield_10030"].shown(), held["customfield_10033"].shown()], ["2026-12-01", "Ana Diaz", "5", "Platform", ""]);
    }

    #[test]
    fn fields_go_to_jira_each_in_its_own_shape() {
        let set = |kind: Kind, to: Held| Set { name: String::new(), kind, to, was: String::new() };
        let named = |id: &str| Named { id: id.into(), name: String::new() };
        let rich = Rich { markdown: "**Now**".into(), kept: Vec::new() };
        let fields = Fields {
            summary: Some("New".into()),
            description: Some(rich.clone()),
            set: vec![
                ("duedate".into(), set(Kind::Date, Held::Text("2026-12-01".into()))),
                ("points".into(), set(Kind::Number, Held::Number(8.0))),
                ("team".into(), set(Kind::Choice, Held::One(named("502")))),
                ("reporter".into(), set(Kind::User, Held::One(named("a1")))),
                ("reviewers".into(), set(Kind::Users, Held::Many(vec![named("a1"), named("b2")]))),
                ("tags".into(), set(Kind::Words, Held::Words(vec!["alpha".into()]))),
                ("parent".into(), set(Kind::Issue, Held::Text("DEMO-1".into()))),
                ("cleared".into(), set(Kind::Choice, Held::None)),
            ],
            ..Fields::default()
        };
        let body: Value = serde_json::from_str(&fields_body(&fields).unwrap()).unwrap();
        let bold = json!({ "type": "doc", "version": 1, "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "Now", "marks": [{ "type": "strong" }] }] }] });
        assert_eq!(body, json!({ "fields": { "summary": "New", "description": bold, "duedate": "2026-12-01", "points": 8.0, "team": { "id": "502" }, "reporter": { "accountId": "a1" }, "reviewers": [{ "accountId": "a1" }, { "accountId": "b2" }], "tags": ["alpha"], "parent": { "key": "DEMO-1" }, "cleared": null } }));
        assert_eq!(comment_edit_body(&rich).unwrap(), json!({ "body": bold }).to_string());
        let lost = Rich { markdown: "nothing left".into(), kept: vec![json!({ "type": "mention", "attrs": { "id": "a1", "text": "@Ana" } })] };
        assert!(fields_body(&Fields { description: Some(lost), ..Fields::default() }).unwrap_err().contains("would drop the mention"));
    }
}
