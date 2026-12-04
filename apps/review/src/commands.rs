//! Everything the app can do, by name. Keys bind these, the command line runs them and the menu offers them. Pure.

pub use modeline::commands::{arg_at, Takes};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Down,
    Up,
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
    NextFile,
    PrevFile,
    NextHunk,
    PrevHunk,
    NextOwned,
    PrevOwned,
    NextThread,
    PrevThread,
    NextTodo,
    PrevTodo,
    NextNew,
    PrevNew,
    PanelLeft,
    PanelRight,
    Open,
    Back,
    Browse,
    Done,
    Comment,
    Insert,
    InsertStart,
    Change,
    Edit,
    Retitle,
    Reply,
    Resolve,
    Yank,
    Paste,
    PasteAbove,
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
    Install,
    Export,
    Import,
    Search,
    SearchNext,
    SearchPrev,
    Write,
    Refresh,
    Discard,
    Approve,
    RequestChanges,
    Request,
    Unrequest,
    Ready,
    Draft,
    Merge,
    Close,
    Reopen,
    Subscribe,
    Unsubscribe,
    Ignore,
    Folder,
    FolderAbove,
    Rename,
    Hidden,
    OwnedOnly,
    Tree,
    Tabs,
    NextTab,
    PrevTab,
    TabLeft,
    TabRight,
    EditSection,
    Activity,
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
    Section,
    Keys,
    Token,
}

/// Where a command does something.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scope {
    Inbox,
    Pr,
}

pub type Command = modeline::commands::Command<Action, Scope>;

const fn c(action: Action, name: &'static str, about: &'static str) -> Command {
    Command::new(action, name, about)
}

/// Every command, in the order the command line lists them.
pub const COMMANDS: &[Command] = &[
    c(Action::Write, "write", "write your edits to GitHub").also(&["w"]),
    c(Action::Refresh, "refresh", "refresh, or open a PR by URL").args("[PR]").also(&["e"]).text(),
    c(Action::Discard, "discard", "drop your edits").also(&["e!"]).plain(),
    c(Action::Undo, "undo", "undo"),
    c(Action::Redo, "redo", "redo"),
    c(Action::Open, "open", "open, fold, follow or edit"),
    c(Action::Back, "back", "back to the inbox").also(&["q"]).on(Scope::Pr),
    c(Action::Browse, "browse", "open on GitHub"),
    c(Action::Approve, "approve", "approve").args("[message]").text(),
    c(Action::RequestChanges, "request-changes", "request changes").args("<message>").also(&["rc"]).asks(),
    c(Action::Request, "request", "ask for a review").args("<people-or-teams>").asks(),
    c(Action::Unrequest, "unrequest", "take back review requests").args("<people-or-teams>").asks(),
    c(Action::Comment, "comment", "comment, or edit the comment here").also(&["review"]).args("[message]"),
    c(Action::Insert, "insert", "write here, caret at the end").also(&["append"]).keyed(),
    c(Action::InsertStart, "insert-start", "write here, caret at the start").keyed(),
    c(Action::Change, "change", "write here, typing over the text").keyed(),
    c(Action::Retitle, "title", "change this PR's title").args("<title>").on(Scope::Pr).asks(),
    c(Action::Edit, "edit", "edit a comment or the description").also(&["rewrite", "describe"]).on(Scope::Pr),
    c(Action::Reply, "reply", "reply, or comment on a line").on(Scope::Pr),
    c(Action::Resolve, "resolve", "resolve or unresolve the thread").on(Scope::Pr),
    c(Action::Done, "done", "mark done or viewed, hide, or delete").also(&["delete"]),
    c(Action::NextTodo, "next todo", "next thing to deal with").on(Scope::Pr),
    c(Action::Yank, "copy", "copy the link, path or text").also(&["yank"]),
    c(Action::Paste, "paste", "paste what you cut below").on(Scope::Inbox),
    c(Action::PasteAbove, "paste above", "paste what you cut above").on(Scope::Inbox),
    c(Action::Ready, "ready", "mark ready for review").plain(),
    c(Action::Draft, "draft", "convert to a draft").plain(),
    c(Action::Merge, "merge", "merge, or queue to merge").also(&["automerge", "queue"]).plain(),
    c(Action::Close, "close", "close without merging").args("[comment]").text(),
    c(Action::Reopen, "reopen", "reopen").plain(),
    c(Action::Subscribe, "subscribe", "get all notifications for this PR").plain(),
    c(Action::Unsubscribe, "unsubscribe", "get notifications only when involved").plain(),
    c(Action::Ignore, "ignore", "get no notifications for this PR").plain(),
    c(Action::Fold, "fold", "fold or unfold"),
    c(Action::FoldOpen, "fold open", "unfold"),
    c(Action::FoldClose, "fold close", "fold"),
    c(Action::FoldAll, "fold all", "fold everything"),
    c(Action::UnfoldAll, "fold none", "unfold everything").also(&["unfold-all"]),
    c(Action::Down, "down", "down").args("[count]").keyed(),
    c(Action::Up, "up", "up").args("[count]").keyed(),
    c(Action::Top, "top", "top, or a row").args("[row]"),
    c(Action::Bottom, "bottom", "bottom, or a row").args("[row]"),
    c(Action::HalfDown, "half-down", "half a page down").keyed(),
    c(Action::HalfUp, "half-up", "half a page up").keyed(),
    c(Action::PageDown, "page-down", "a page down").keyed(),
    c(Action::PageUp, "page-up", "a page up").keyed(),
    c(Action::Center, "center", "center the cursor").keyed(),
    c(Action::NextObject, "next", "next comment, file or group").also(&["next-object"]),
    c(Action::PrevObject, "prev", "previous comment, file or group").also(&["prev-object"]),
    c(Action::NextFile, "next file", "next file").on(Scope::Pr),
    c(Action::PrevFile, "prev file", "previous file").on(Scope::Pr),
    c(Action::NextHunk, "next hunk", "next hunk").on(Scope::Pr),
    c(Action::PrevHunk, "prev hunk", "previous hunk").on(Scope::Pr),
    c(Action::NextOwned, "next owned", "next file you own").on(Scope::Pr),
    c(Action::PrevOwned, "prev owned", "previous file you own").on(Scope::Pr),
    c(Action::NextThread, "next thread", "next comment").on(Scope::Pr),
    c(Action::PrevThread, "prev thread", "previous comment").on(Scope::Pr),
    c(Action::PrevTodo, "prev todo", "previous thing to deal with").on(Scope::Pr),
    c(Action::NextNew, "next new", "next new comment or event").on(Scope::Pr),
    c(Action::PrevNew, "prev new", "previous new comment or event").on(Scope::Pr),
    c(Action::JumpBack, "jump-back", "back to where you jumped from").keyed(),
    c(Action::JumpForward, "jump-forward", "forward again").keyed(),
    c(Action::PanelLeft, "panel-left", "go to the file tree").on(Scope::Pr).keyed(),
    c(Action::PanelRight, "panel-right", "go to the diff").on(Scope::Pr).keyed(),
    c(Action::Visual, "visual", "start or stop selecting").keyed(),
    c(Action::SelectDown, "select-down", "select down").keyed(),
    c(Action::SelectUp, "select-up", "select up").keyed(),
    c(Action::Deselect, "deselect", "stop selecting or highlighting").keyed(),
    c(Action::Search, "search", "search").args("[text]"),
    c(Action::SearchNext, "search-next", "next match").keyed(),
    c(Action::SearchPrev, "search-prev", "previous match").keyed(),
    c(Action::Folder, "folder", "create folder below").args("<name>").also(&["new", "new-below", "folder-below"]).on(Scope::Inbox).asks(),
    c(Action::FolderAbove, "folder-above", "create folder above").args("<name>").also(&["folder!", "new-above"]).on(Scope::Inbox).asks(),
    c(Action::Rename, "rename", "rename folder").args("<name>").on(Scope::Inbox).asks(),
    c(Action::Hidden, "hidden", "show or hide hidden PRs").on(Scope::Inbox).plain(),
    c(Action::OwnedOnly, "owned-only", "show only files you own").args("[on|off]").text(),
    c(Action::Tabs, "tabs", "show inbox sections as tabs").args("[on|off]").on(Scope::Inbox).text(),
    c(Action::NextTab, "next tab", "next inbox section").on(Scope::Inbox),
    c(Action::PrevTab, "prev tab", "previous inbox section").on(Scope::Inbox),
    c(Action::TabLeft, "tab left", "move this section's tab left").on(Scope::Inbox).keyed(),
    c(Action::TabRight, "tab right", "move this section's tab right").on(Scope::Inbox).keyed(),
    c(Action::EditSection, "tab edit", "edit this section's search").on(Scope::Inbox),
    c(Action::Tree, "tree", "show or hide the file tree").args("[on|off]").on(Scope::Pr).text(),
    c(Action::Font, "font", "set the font for prose").args("[family]").text(),
    c(Action::MonoFont, "mono-font", "set the font for code").args("[family]").text(),
    c(Action::FontSize, "font-size", "set the text size in pixels").args("<pixels>").asks(),
    c(Action::Theme, "theme", "set the colour theme, or the next").args("[name]").text(),
    c(Action::Color, "color", "set one of the theme's colours").args("<name> <#rrggbb>").asks(),
    c(Action::Activity, "activity", "show or hide timeline events").args("[on|off]").on(Scope::Pr).text(),
    c(Action::Config, "config", "edit your config").also(&["sections", "keymap"]).plain(),
    c(Action::Map, "map", "bind keys to a command").args("<keys> <command>").asks(),
    c(Action::Nmap, "nmap", "bind keys, without a selection").args("<keys> <command>").asks(),
    c(Action::Vmap, "vmap", "bind keys, with a selection").args("<keys> <command>").asks(),
    c(Action::Unmap, "unmap", "unbind keys").args("<keys>").asks(),
    c(Action::Nunmap, "nunmap", "unbind keys, without a selection").args("<keys>").asks(),
    c(Action::Vunmap, "vunmap", "unbind keys, with a selection").args("<keys>").asks(),
    c(Action::Section, "section", "add or change an inbox section").args("<title> <search>").on(Scope::Inbox).asks(),
    c(Action::Keys, "keys", "use vim or standard keys").args("<vim|standard>").asks(),
    c(Action::Token, "token", "set the GitHub token").args("<token>").asks(),
    c(Action::Command, "command", "list and run commands").keyed(),
    c(Action::Help, "help", "list keys"),
    c(Action::Install, "install", "install as an app"),
    c(Action::Export, "export", "save your data to a file"),
    c(Action::Import, "import", "load your data from a file"),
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
    fn every_name_means_one_command() {
        let names: Vec<&str> = COMMANDS.iter().flat_map(|c| std::iter::once(c.name).chain(c.aliases.iter().copied())).collect();
        for name in &names {
            assert_eq!(names.iter().filter(|n| n == &name).count(), 1, "{name}");
        }
        assert_eq!(named("w").unwrap().action, Action::Write);
        assert_eq!(named("next_file").unwrap().action, Action::NextFile, "old keymaps still read");
        assert_eq!(named("delete").unwrap().action, Action::Done);
        assert!(named("fly").is_none());
    }

    #[test]
    fn knows_which_part_is_being_typed() {
        let args = of(Action::Section).args;
        assert_eq!([arg_at(args, ""), arg_at(args, "Mine"), arg_at(args, "Mine is:pr"), arg_at(args, "Mine is:pr is:open")], [0, 0, 1, 1]);
        assert_eq!(arg_at(args, "\"My PRs"), 0, "a quoted title is one part");
        assert_eq!(arg_at(args, "\"My PRs\" is:pr"), 1);
        assert_eq!(arg_at(of(Action::Approve).args, "looks good to me"), 0);
    }

    #[test]
    fn matches_by_name_then_by_what_it_does() {
        let names = |typed, scope| matching(typed, scope).iter().map(|c| c.name).collect::<Vec<_>>();
        assert_eq!(names("e", Scope::Pr)[0], "refresh", "an alias in full comes first");
        assert_eq!(names("req", Scope::Pr), ["request-changes", "request", "unrequest"]);
        assert!(names("notifications", Scope::Pr).contains(&"subscribe"), "found by what it does");
        assert!(!names("hunk", Scope::Inbox).contains(&"next hunk"), "a PR's commands stay out of the inbox");
        assert_eq!(names("next-hunk", Scope::Inbox), ["next hunk"]);
        assert_eq!(names("", Scope::Pr).len(), COMMANDS.iter().filter(|c| c.scope != Some(Scope::Inbox) && !c.name.contains(' ') && !c.keyed).count());
        assert_eq!(names("down", Scope::Pr), ["down"], "a key's command, named in full");
        assert!(!names("dow", Scope::Pr).contains(&"down"));
    }

    #[test]
    fn subcommands_show_once_their_command_is_typed() {
        let names = |typed| matching(typed, Scope::Pr).iter().map(|c| c.name).collect::<Vec<_>>();
        assert_eq!(names("fol")[0], "fold");
        assert!(!names("fol").iter().chain(&names("")).any(|name| name.contains(' ')), "fold's subcommands wait for it");
        assert_eq!(names("hunk"), ["next hunk", "prev hunk"], "found by its own word");
        assert_eq!(names("fold")[..5], ["fold", "fold open", "fold close", "fold all", "fold none"]);
        assert_eq!(names("fold o"), ["fold open"]);
        assert_eq!(names("fold-o"), ["fold open"]);
        assert_eq!(subs("fold").map(|(word, _)| word).collect::<Vec<_>>(), ["open", "close", "all", "none"]);
        assert_eq!(subs("approve").count(), 0);
        let read = |line| split(line).map(|(c, rest)| (c.action, rest));
        assert_eq!(read("fold open"), Some((Action::FoldOpen, None)));
        assert_eq!(read("fold-open"), Some((Action::FoldOpen, None)), "as keymaps write it");
        assert_eq!(read("unfold-all"), Some((Action::UnfoldAll, None)), "an old name");
        assert_eq!(read("next file 3"), Some((Action::NextFile, Some("3"))));
        assert_eq!(read("fold 2"), Some((Action::Fold, Some("2"))));
        assert_eq!(read("approve looks good"), Some((Action::Approve, Some("looks good"))));
        assert_eq!(read("fly away"), None);
    }
}
