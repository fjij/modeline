//! Your config: a file of commands, each of which can also be typed on the command line. Pure.

pub use modeline::rc::Paint;
use modeline::rc::{commands, spans, titled};

use crate::model::Grouping;

/// A saved filter, shown as a tab: the issues its JQL finds, in the order it finds them.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub title: String,
    pub jql: String,
    /// Whether it shows as a board's columns, not a list.
    pub board: bool,
    /// What its issues are grouped by: a list's folds, or a board's columns.
    pub group: Grouping,
}

/// The config's commands that start with a view's title.
const TITLED: &[&str] = &["view", "layout", "group"];
/// Those, and the one that starts with a colour's name.
const KEYED: &[&str] = &["view", "layout", "group", "color"];

/// What the config comes to.
#[derive(Clone, Debug, PartialEq)]
pub struct Rc {
    /// The main screen's views, each a tab, left to right.
    pub views: Vec<View>,
    /// Whether keys are the standard ones, not vim's.
    pub standard: bool,
    /// The `map` and `unmap` lines, in order: bindings on top of the ones the keys come with.
    pub maps: Vec<String>,
    /// The fonts to try first for prose and for code: empty for the usual ones. And prose's size in pixels,
    /// which everything else grows or shrinks with.
    pub font: String,
    pub mono_font: String,
    pub font_size: f64,
    /// The colour theme's name, and the colours set on top of it, each by its name.
    pub theme: String,
    pub colors: Vec<(String, String)>,
    /// Where the local proxy that forwards to Jira listens.
    pub proxy: String,
    /// The project new issues go in when their view doesn't say, and the type they're made as.
    pub project: String,
    pub issue_type: String,
}

pub const DEFAULT: &str = r#"" Config: one command a line. Typing one after : keeps it here.
" A line that starts with \ carries on the line before. Save it empty to reset.

" Views, each a tab: view <title> <JQL>
" A view is a list grouped by status, unless lines after it say otherwise:
"   layout <title> list|board
"   group <title> status|sprint|assignee|none
" Add `project = KEY AND` to a view's JQL to keep it to one project.
view "My sprint" sprint in openSprints() AND assignee = currentUser() ORDER BY rank
layout "My sprint" board
view "Triage" labels = triage AND statusCategory != Done ORDER BY rank
view Backlog statusCategory != Done ORDER BY rank
group Backlog sprint

" Keys: vim or standard. Bind your own with map, nmap, vmap and unmap:
"   map ga assign
keys vim

" Text: its size in pixels, and the fonts to try first for prose and for code:
"   font Inter
"   mono-font JetBrains Mono
font-size 13

" Colours: a theme, and any of its colours set to another.
"   theme system | light | dark | solarized-light | solarized-dark | gruvbox-dark | nord |
"         catppuccin-mocha | tokyo-night
"   color accent #ff8800
" The colours: bg surface text muted accent selection cursor search border add del hunk good bad wait
" merged on-fill, and for code: keyword string comment number type function
theme system

" New issues: the type they're made as, and the project they go in when a view's issues and JQL don't say:
"   project KEY
issue-type Task

" Where the proxy that forwards to Jira listens. See the README.
proxy http://127.0.0.1:8084
"#;

/// The size prose is drawn at unless a config says another.
pub const FONT_SIZE: f64 = 13.0;

/// A line of a config in parts, each with what it is. Together the parts are the whole line.
pub fn paint(line: &str) -> Vec<(Paint, &str)> {
    modeline::rc::paint(line, KEYED)
}

/// The config with `command` kept in it: in place of the command that set the same thing, or at the end.
pub fn keep(text: &str, command: &str) -> String {
    let titled = TITLED.contains(&command.split(' ').next().unwrap_or_default());
    modeline::rc::keep(&if titled { with_views(text) } else { text.to_string() }, command, KEYED)
}

/// The view a command is about, if it's one of the commands that start with a view's title.
fn view_of(command: &str) -> Option<&str> {
    let (name, rest) = command.split_once(' ')?;
    TITLED.contains(&name).then(|| titled(rest).map(|(title, _)| title)).flatten()
}

/// The config with its views spelled out: one that has none of its own gets the usual ones, so they can be
/// added to, changed and moved.
pub fn with_views(text: &str) -> String {
    if spans(text).iter().any(|(.., command)| command.starts_with("view ")) {
        return text.to_string();
    }
    let usual: Vec<String> = spans(DEFAULT).into_iter().filter(|(.., command)| view_of(command).is_some()).map(|(.., command)| command).collect();
    format!("{}\n{}\n", text.trim_end(), usual.join("\n"))
}

/// The config without the view called `title`, or what says how it shows.
pub fn without(text: &str, title: &str) -> String {
    modeline::rc::respun(&with_views(text), |(.., command), lines| if view_of(command) == Some(title) { Vec::new() } else { lines.iter().map(|line| line.to_string()).collect() })
}

/// The config with the view called `from` called `to`, in every line that names it.
pub fn renamed(text: &str, from: &str, to: &str) -> String {
    let named = if to.contains(' ') { format!("\"{to}\"") } else { to.to_string() };
    modeline::rc::respun(&with_views(text), |(.., command), lines| {
        let mut lines: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
        if view_of(command) == Some(from) {
            // The title is the second thing on the command's first line, in quotes or not.
            let (name, rest) = lines[0].trim_start().split_once(' ').unwrap_or_default();
            let after = rest.trim_start().strip_prefix('"').and_then(|quoted| quoted.split_once('"')).or(rest.trim_start().split_once(' ')).map_or("", |(_, after)| after);
            lines[0] = format!("{name} {named} {}", after.trim_start());
        }
        lines
    })
}

/// The config with the view called `title` moved `by` places among the views.
pub fn moved(text: &str, title: &str, by: isize) -> String {
    modeline::rc::moved(&with_views(text), "view", title, by)
}

/// Reads a config. `binds` says what's wrong with a `map` or `unmap` line, if anything.
pub fn parse(text: &str, binds: impl Fn(&str) -> Result<(), String>) -> Result<Rc, String> {
    let mut rc = Rc { views: Vec::new(), standard: false, maps: Vec::new(), font: String::new(), mono_font: String::new(), font_size: FONT_SIZE, theme: "system".into(), colors: Vec::new(), proxy: "http://127.0.0.1:8084".into(), project: String::new(), issue_type: "Task".into() };
    let mut shows: Vec<(usize, String, String)> = Vec::new();
    for (n, command) in commands(text) {
        let err = |msg: String| format!("line {n}: {msg}");
        let (name, rest) = command.split_once(' ').map_or((command.as_str(), ""), |(name, rest)| (name, rest.trim()));
        // One of two words, as a yes or no.
        let either = |yes: &str, no: &str| match rest {
            _ if rest == yes => Ok(true),
            _ if rest == no => Ok(false),
            _ => Err(err(format!("say `{name} {no}` or `{name} {yes}`"))),
        };
        match name {
            "view" => {
                let (title, jql) = titled(rest).ok_or_else(|| err("expected `view <title> <JQL>`".into()))?;
                match rc.views.iter_mut().find(|v| v.title == title) {
                    Some(same) => same.jql = jql.to_string(),
                    None => rc.views.push(View { title: title.to_string(), jql: jql.to_string(), board: false, group: Grouping::default() }),
                }
            }
            // How views show is read once all of them are known.
            "layout" | "group" => shows.push((n, name.to_string(), rest.to_string())),
            "keys" => rc.standard = either("standard", "vim")?,
            "theme" if modeline::theme::names().contains(&rest) => rc.theme = rest.to_string(),
            "theme" => return Err(err(format!("say `theme` and one of: {}", modeline::theme::names().join(", ")))),
            "color" => {
                let (color, hex) = rest.split_once(' ').map_or((rest, ""), |(color, hex)| (color, hex.trim()));
                modeline::theme::check_color(color, hex).map_err(err)?;
                rc.colors.retain(|(set, _)| set != color);
                rc.colors.push((color.to_string(), hex.to_string()));
            }
            "font" => rc.font = rest.to_string(),
            "mono-font" => rc.mono_font = rest.to_string(),
            "font-size" => rc.font_size = rest.parse().ok().filter(|px| (8.0..=32.0).contains(px)).ok_or_else(|| err("say `font-size <pixels>`, from 8 to 32".into()))?,
            // Only a server on this machine: the proxy is what holds your token.
            "proxy" if ["http://127.0.0.1:", "http://localhost:"].iter().any(|local| rest.starts_with(local)) => rc.proxy = rest.trim_end_matches('/').to_string(),
            "proxy" => return Err(err("say `proxy http://127.0.0.1:<port>`".into())),
            "project" if !rest.is_empty() && !rest.contains(' ') => rc.project = rest.to_uppercase(),
            "project" => return Err(err("say `project <KEY>`".into())),
            "issue-type" if !rest.is_empty() => rc.issue_type = rest.to_string(),
            "issue-type" => return Err(err("say `issue-type <name>`, like Task".into())),
            _ if name.ends_with("map") => {
                binds(&command).map_err(err)?;
                rc.maps.push(command);
            }
            _ => return Err(err(format!("`{name}` isn't something a config sets"))),
        }
    }
    // A main screen needs views: with none of its own, a config gets the usual ones.
    if rc.views.is_empty() {
        rc.views = parse(DEFAULT, binds)?.views;
    }
    // A layout or grouping is for the view it names, wherever its line is, or with no title, for every view.
    for (n, name, rest) in shows {
        let err = |msg: String| format!("line {n}: {msg}");
        let (title, value) = titled(&rest).map_or((None, rest.as_str()), |(title, value)| (Some(title), value));
        let views: Vec<&mut View> = rc.views.iter_mut().filter(|view| title.is_none_or(|title| view.title == title)).collect();
        if views.is_empty() {
            return Err(err(format!("no view called {}", title.unwrap_or_default())));
        }
        match (name.as_str(), value, Grouping::named(value)) {
            ("layout", "list" | "board", _) => views.into_iter().for_each(|view| view.board = value == "board"),
            ("group", _, Some(group)) => views.into_iter().for_each(|view| view.group = group),
            ("layout", ..) => return Err(err("say `layout <title> list` or `layout <title> board`".into())),
            _ => return Err(err("say `group <title>` then status, sprint, assignee or none".into())),
        }
    }
    Ok(rc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Rc, String> {
        parse(text, |line| if line.contains("fly") { Err("unknown action `fly`".into()) } else { Ok(()) })
    }

    #[test]
    fn reads_each_kind_of_command() {
        let rc = read(DEFAULT).unwrap();
        let titles: Vec<&str> = rc.views.iter().map(|v| v.title.as_str()).collect();
        assert_eq!(titles, ["My sprint", "Triage", "Backlog"]);
        let shows: Vec<(bool, Grouping)> = rc.views.iter().map(|v| (v.board, v.group)).collect();
        assert_eq!(shows, [(true, Grouping::Status), (false, Grouping::Status), (false, Grouping::Sprint)]);
        assert!(!rc.standard && rc.maps.is_empty() && rc.proxy == "http://127.0.0.1:8084");
        assert_eq!((rc.project.as_str(), rc.issue_type.as_str()), ("", "Task"));
        let rc = read("project demo\nissue-type User Story\n").unwrap();
        assert_eq!((rc.project.as_str(), rc.issue_type.as_str()), ("DEMO", "User Story"));
        assert!(read("project\n").is_err() && read("issue-type\n").is_err());

        let rc = read("view Team project = A\n  \\ AND sprint in openSprints()\nview Mine assignee = currentUser()\ngroup Team assignee\nlayout board\nkeys standard\nmap ga assign\nproxy http://localhost:9000/\n").unwrap();
        let team = View { title: "Team".into(), jql: "project = A AND sprint in openSprints()".into(), board: true, group: Grouping::Assignee };
        assert_eq!(rc.views, [team, View { title: "Mine".into(), jql: "assignee = currentUser()".into(), board: true, group: Grouping::Status }], "a layout with no title is every view's");
        assert!(rc.standard && rc.maps == ["map ga assign"] && rc.proxy == "http://localhost:9000");
        assert_eq!(read("view Team project = B\nlayout Team board\nview Team project = A\n").unwrap().views[0].board, true, "a view's JQL can change and its layout stay");
        assert_eq!(read("keys vim\n").unwrap().views.len(), 3, "no views of its own means the usual ones");
    }

    #[test]
    fn says_which_line_is_wrong() {
        assert_eq!(read("keys vim\n\" a comment\nmap x fly\n").unwrap_err(), "line 3: unknown action `fly`");
        assert!(read("assign me\n").unwrap_err().starts_with("line 1"));
        assert!(read("view Lonely\n").is_err() && read("view A x = 1\nlayout A grid\n").is_err() && read("view A x = 1\ngroup A colour\n").is_err());
        assert_eq!(read("layout Missing board\n").unwrap_err(), "line 1: no view called Missing");
        assert!(read("layout Backlog board\n").unwrap().views[2].board, "the usual views can be shown another way");
        assert!(read("proxy https://elsewhere.example\n").is_err(), "the proxy is on this machine");
    }

    #[test]
    fn views_can_be_removed_renamed_and_moved_and_nothing_else_changes() {
        let text = "\" mine\nview \"My issues\" assignee = currentUser()\n  \\ ORDER BY rank\nlayout \"My issues\" board\nkeys vim\nview Team project = A\ngroup Team sprint\nview Old project = B\n";
        assert_eq!(without(text, "My issues"), "\" mine\nkeys vim\nview Team project = A\ngroup Team sprint\nview Old project = B\n");
        assert_eq!(renamed(text, "My issues", "Mine"), text.replace("\"My issues\"", "Mine"));
        assert_eq!(renamed(text, "Team", "Our team"), text.replace("Team", "\"Our team\""));
        let last = "\" mine\nview Old project = B\nlayout \"My issues\" board\nkeys vim\nview \"My issues\" assignee = currentUser()\n  \\ ORDER BY rank\ngroup Team sprint\nview Team project = A\n";
        assert_eq!(moved(text, "Old", -2), last, "the view lines trade places, with the lines that carry them on");
        assert_eq!(moved(text, "Old", 1), text, "the last can go no further");
        let titles = |text: &str| read(text).unwrap().views.into_iter().map(|view| view.title).collect::<Vec<_>>();
        assert_eq!(titles(&moved(text, "My issues", 1)), ["Team", "My issues", "Old"]);
        assert_eq!(read(&moved(text, "My issues", 2)).unwrap().views[2].board, true, "a moved view shows as it did");
        let apart = "view A x = 1\n\" and\n  \\ AND y = 2\nview B z = 3\n";
        assert_eq!(without(apart, "A"), "view B z = 3\n", "a comment before a carried-on line goes with its view");
        assert_eq!(moved(apart, "A", 1), "view B z = 3\nview A x = 1\n\" and\n  \\ AND y = 2\n");
    }

    #[test]
    fn a_config_with_no_views_gets_the_usual_ones_spelled_out_to_change_them() {
        assert_eq!(titles_of(&keep("keys vim\n", "view New project = A")), ["My sprint", "Triage", "Backlog", "New"]);
        assert_eq!(titles_of(&without("keys vim\n", "Triage")), ["My sprint", "Backlog"]);
        assert!(read(&moved("keys vim\n", "Backlog", -2)).unwrap().views[0].group == Grouping::Sprint);
        assert_eq!(keep("keys vim\n", "keys standard"), "keys standard\n", "but not for what isn't about views");
    }

    fn titles_of(text: &str) -> Vec<String> {
        read(text).unwrap().views.into_iter().map(|view| view.title).collect()
    }

    #[test]
    fn keeps_a_view_in_place_of_the_one_with_its_title() {
        let text = "view \"My issues\" assignee = currentUser()\nlayout \"My issues\" list\nview Team project = A\n";
        assert_eq!(keep(text, "view \"My issues\" project = A"), "view \"My issues\" project = A\nlayout \"My issues\" list\nview Team project = A\n");
        assert_eq!(keep(text, "layout \"My issues\" board"), "view \"My issues\" assignee = currentUser()\nlayout \"My issues\" board\nview Team project = A\n");
        assert!(keep(text, "layout Team board").ends_with("view Team project = A\nlayout Team board\n"), "another view's layout is its own");
        assert_eq!(paint("view Team project = A")[1], (Paint::Plain, " "));
        assert_eq!(paint("view Team project = A")[2], (Paint::Title, "Team"));
    }
}
