//! Everything the app can do, by name. Keys bind these, the command line runs them and the menu offers them. Pure.

pub use modeline::commands::{arg_at, Takes};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Down,
    Up,
    Left,
    Right,
    Top,
    Bottom,
    HalfDown,
    HalfUp,
    PageDown,
    PageUp,
    SelectDown,
    SelectUp,
    Center,
    JumpBack,
    JumpForward,
    NextObject,
    PrevObject,
    NextView,
    PrevView,
    Open,
    Back,
    Browse,
    Yank,
    Fold,
    FoldOpen,
    FoldClose,
    FoldAll,
    UnfoldAll,
    Visual,
    Deselect,
    Undo,
    Redo,
    Command,
    Help,
    Export,
    Import,
    Search,
    SearchNext,
    SearchPrev,
    Write,
    Refresh,
    Discard,
    New,
    Summary,
    Describe,
    Set,
    Kind,
    Project,
    IssueType,
    Tab,
    TabLeft,
    TabRight,
    EditView,
    Insert,
    Rename,
    Group,
    Sprint,
    Status,
    StatusNext,
    StatusPrev,
    Assign,
    Unassign,
    Priority,
    Labels,
    Components,
    Versions,
    Comment,
    Done,
    Layout,
    Filter,
    View,
    Font,
    MonoFont,
    FontSize,
    Theme,
    Color,
    Config,
    Map,
    Nmap,
    Vmap,
    Unmap,
    Nunmap,
    Vunmap,
    Keys,
    Proxy,
}

/// Where a command does something, if not everywhere: on the main screen's list or board, or in an open issue.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scope {
    Main,
    Issue,
}

pub type Command = modeline::commands::Command<Action, Scope>;

const fn c(action: Action, name: &'static str, about: &'static str) -> Command {
    Command::new(action, name, about)
}

/// Every command, in the order the command line lists them.
pub const COMMANDS: &[Command] = &[
    c(Action::Write, "write", "write your edits to Jira").also(&["w"]),
    c(Action::Refresh, "refresh", "refresh, or open an issue by key").args("[issue]").also(&["e"]).text(),
    c(Action::Discard, "discard", "drop your edits").also(&["e!"]).plain(),
    c(Action::Undo, "undo", "undo"),
    c(Action::Redo, "redo", "redo"),
    c(Action::Open, "open", "open, fold, follow or edit"),
    c(Action::Back, "back", "back to the views").also(&["q"]).on(Scope::Issue),
    c(Action::Browse, "browse", "open in Jira"),
    c(Action::New, "new", "make an issue here").args("<summary>").on(Scope::Main).asks(),
    c(Action::Summary, "summary", "change an issue's summary").args("<summary>").asks(),
    c(Action::Kind, "type", "change a new issue's type").args("<type>").asks(),
    c(Action::Describe, "describe", "write an issue's description").plain(),
    c(Action::Set, "set", "set a field of an issue").args("<field> <value>").asks(),
    c(Action::Status, "status", "move to a status").args("<status>").also(&["move"]).asks(),
    c(Action::StatusNext, "status next", "move to the next status").plain(),
    c(Action::StatusPrev, "status prev", "move to the previous status").plain(),
    c(Action::Sprint, "sprint", "move to a sprint, or to none").args("<sprint|none>").asks(),
    c(Action::Assign, "assign", "assign to someone, or to me").args("<person>").asks(),
    c(Action::Unassign, "unassign", "assign to nobody").plain(),
    c(Action::Priority, "priority", "set the priority").args("<priority>").asks(),
    c(Action::Labels, "labels", "add or remove labels").args("<label|-label>").also(&["label"]).asks(),
    c(Action::Components, "components", "add or remove components").args("<name,-name>").also(&["component"]).asks(),
    c(Action::Versions, "versions", "add or remove fix versions").args("<name,-name>").also(&["fix-versions"]).asks(),
    c(Action::Comment, "comment", "add a comment, or edit a draft").args("[text]").text(),
    c(Action::Done, "done", "delete a draft, view or planned edit").also(&["delete"]),
    c(Action::Yank, "copy", "copy the link or text").also(&["yank"]),
    c(Action::Tab, "tab", "go to a view by its name").args("<view>").on(Scope::Main).asks(),
    c(Action::TabLeft, "tab left", "move this view's tab left").on(Scope::Main).plain(),
    c(Action::TabRight, "tab right", "move this view's tab right").on(Scope::Main).plain(),
    c(Action::EditView, "edit", "edit this view's filter").on(Scope::Main),
    c(Action::Insert, "insert", "write here: filter, summary, comment").keyed(),
    c(Action::Rename, "rename", "rename this view").args("<title>").on(Scope::Main).asks(),
    c(Action::Layout, "layout", "show this view as a list or board").args("[list|board]").on(Scope::Main).text(),
    c(Action::Group, "group", "group by status, sprint or assignee").args("<status|sprint|assignee|none>").on(Scope::Main).asks(),
    c(Action::Filter, "filter", "narrow what shows for now").args("[words]").on(Scope::Main).asks(),
    c(Action::Fold, "fold", "fold or unfold"),
    c(Action::FoldOpen, "fold open", "unfold"),
    c(Action::FoldClose, "fold close", "fold"),
    c(Action::FoldAll, "fold all", "fold everything"),
    c(Action::UnfoldAll, "fold none", "unfold everything"),
    c(Action::Down, "down", "down").args("[count]").keyed(),
    c(Action::Up, "up", "up").args("[count]").keyed(),
    c(Action::Left, "left", "the column or tab to the left").on(Scope::Main).keyed(),
    c(Action::Right, "right", "the column or tab to the right").on(Scope::Main).keyed(),
    c(Action::Top, "top", "top, or a row").args("[row]"),
    c(Action::Bottom, "bottom", "bottom, or a row").args("[row]"),
    c(Action::HalfDown, "half-down", "half a page down").keyed(),
    c(Action::HalfUp, "half-up", "half a page up").keyed(),
    c(Action::PageDown, "page-down", "a page down").keyed(),
    c(Action::PageUp, "page-up", "a page up").keyed(),
    c(Action::Center, "center", "center the cursor").keyed(),
    c(Action::NextObject, "next", "next heading, column or comment"),
    c(Action::PrevObject, "prev", "previous heading, column or comment"),
    c(Action::NextView, "next view", "the next view's tab").also(&["next tab"]).on(Scope::Main),
    c(Action::PrevView, "prev view", "the previous view's tab").also(&["prev tab"]).on(Scope::Main),
    c(Action::JumpBack, "jump-back", "back to where you jumped from").keyed(),
    c(Action::JumpForward, "jump-forward", "forward again").keyed(),
    c(Action::Visual, "visual", "start or stop selecting").keyed(),
    c(Action::SelectDown, "select-down", "select down").keyed(),
    c(Action::SelectUp, "select-up", "select up").keyed(),
    c(Action::Deselect, "deselect", "stop selecting or highlighting").keyed(),
    c(Action::Search, "search", "search").args("[text]"),
    c(Action::SearchNext, "search-next", "next match").keyed(),
    c(Action::SearchPrev, "search-prev", "previous match").keyed(),
    c(Action::View, "view", "add or change a view").args("<title> <JQL>").asks(),
    c(Action::Font, "font", "set the font for prose").args("[family]").text(),
    c(Action::MonoFont, "mono-font", "set the font for code").args("[family]").text(),
    c(Action::FontSize, "font-size", "set the text size in pixels").args("<pixels>").asks(),
    c(Action::Theme, "theme", "set the colour theme, or the next").args("[name]").text(),
    c(Action::Color, "color", "set one of the theme's colours").args("<name> <#rrggbb>").asks(),
    c(Action::Config, "config", "edit your config").also(&["views", "keymap"]).plain(),
    c(Action::Map, "map", "bind keys to a command").args("<keys> <command>").asks(),
    c(Action::Nmap, "nmap", "bind keys, without a selection").args("<keys> <command>").asks(),
    c(Action::Vmap, "vmap", "bind keys, with a selection").args("<keys> <command>").asks(),
    c(Action::Unmap, "unmap", "unbind keys").args("<keys>").asks(),
    c(Action::Nunmap, "nunmap", "unbind keys, without a selection").args("<keys>").asks(),
    c(Action::Vunmap, "vunmap", "unbind keys, with a selection").args("<keys>").asks(),
    c(Action::Keys, "keys", "use vim or standard keys").args("<vim|standard>").asks(),
    c(Action::Project, "project", "the project new issues go in").args("<KEY>").asks(),
    c(Action::IssueType, "issue-type", "the type new issues are made as").args("<type>").asks(),
    c(Action::Proxy, "proxy", "say where the Jira proxy listens").args("<address>").asks(),
    c(Action::Command, "command", "list and run commands").keyed(),
    c(Action::Export, "export", "save your data to a file"),
    c(Action::Import, "import", "load your data from a file"),
    c(Action::Help, "help", "list keys"),
];

/// The command called `name`, or that answers to it.
pub fn named(name: &str) -> Option<&'static Command> {
    modeline::commands::named(COMMANDS, name)
}

/// The command a line starts with, and what follows it. A subcommand is two words, like `fold open`.
pub fn split(line: &str) -> Option<(&'static Command, Option<&str>)> {
    modeline::commands::split(COMMANDS, line)
}

/// The subcommands of the command called `head`, each with its own word: `open` for `fold open`.
pub fn subs(head: &str) -> impl Iterator<Item = (&'static str, &'static Command)> {
    modeline::commands::subs(COMMANDS, head)
}

pub fn of(action: Action) -> &'static Command {
    modeline::commands::of(COMMANDS, action)
}

/// The commands that fit what's typed so far, best first. Commands for another screen than `scope` are left
/// out, unless named in full.
pub fn matching(typed: &str, scope: Scope) -> Vec<&'static Command> {
    modeline::commands::matching(COMMANDS, typed, scope)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_means_one_command_and_says_what_it_does_briefly() {
        let names: Vec<&str> = COMMANDS.iter().flat_map(|c| std::iter::once(c.name).chain(c.aliases.iter().copied())).collect();
        for name in &names {
            assert_eq!(names.iter().filter(|n| n == &name).count(), 1, "{name}");
        }
        for command in COMMANDS {
            assert!(command.about.len() <= 36, "{} says too much", command.name);
        }
        assert_eq!(named("w").unwrap().action, Action::Write);
        assert_eq!(named("move").unwrap().action, Action::Status);
    }

    #[test]
    fn a_status_is_a_name_or_a_step() {
        let read = |line| split(line).map(|(c, rest)| (c.action, rest));
        assert_eq!(read("status In Progress"), Some((Action::Status, Some("In Progress"))));
        assert_eq!(read("status next"), Some((Action::StatusNext, None)));
        assert_eq!(read("status-prev"), Some((Action::StatusPrev, None)), "as keymaps write it");
        assert_eq!(read("labels infra -bug"), Some((Action::Labels, Some("infra -bug"))));
    }

    #[test]
    fn lists_only_what_fits_the_screen() {
        let names = |typed, scope| matching(typed, scope).iter().map(|c| c.name).collect::<Vec<_>>();
        assert!(names("", Scope::Main).contains(&"layout") && !names("", Scope::Issue).contains(&"layout"));
        assert!(names("", Scope::Issue).contains(&"back") && !names("", Scope::Main).contains(&"back"));
        assert!(!names("", Scope::Main).iter().any(|name| name.contains(' ') || *name == "down"), "subcommands and keys' commands wait");
        assert_eq!(names("view", Scope::Main)[..3], ["view", "next view", "prev view"]);
        assert_eq!(split("next-tab 2").map(|(c, rest)| (c.action, rest)), Some((Action::NextView, Some("2"))), "tabs are views");
    }
}
