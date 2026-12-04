//! Everything the board can do, by name. Keys bind these, the command line runs them and the menu offers them. Pure.

pub use modeline::commands::{arg_at, Takes};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    SelectLeft,
    SelectDown,
    SelectUp,
    SelectRight,
    FirstTask,
    LastTask,
    FirstColumn,
    LastColumn,
    MoveLeft,
    MoveDown,
    MoveUp,
    MoveRight,
    InsertBelow,
    InsertAbove,
    NewColumnAfter,
    NewColumnBefore,
    Rename,
    RenameStart,
    Change,
    Delete,
    Yank,
    PasteAfter,
    PasteBefore,
    Visual,
    Search,
    SearchNext,
    SearchPrev,
    Deselect,
    Undo,
    Redo,
    Repeat,
    Command,
    Help,
    Config,
    Map,
    Nmap,
    Vmap,
    Unmap,
    Nunmap,
    Vunmap,
    Keys,
    Theme,
    Color,
    Font,
    MonoFont,
    FontSize,
    Install,
    Export,
    Import,
}

/// The board is the only screen there is.
pub type Command = modeline::commands::Command<Action, ()>;

const fn c(action: Action, name: &'static str, about: &'static str) -> Command {
    Command::new(action, name, about)
}

/// Every command, in the order `:help` lists them. The names a keymap saved before there was a command line
/// used still work.
pub const COMMANDS: &[Command] = &[
    c(Action::SelectLeft, "left", "left").also(&["select_left"]).keyed(),
    c(Action::SelectDown, "down", "down").also(&["select_down"]).keyed(),
    c(Action::SelectUp, "up", "up").also(&["select_up"]).keyed(),
    c(Action::SelectRight, "right", "right").also(&["select_right"]).keyed(),
    c(Action::FirstTask, "top", "first task, or a task").also(&["first_task"]).args("[task]"),
    c(Action::LastTask, "bottom", "last task, or a task").also(&["last_task"]).args("[task]"),
    c(Action::FirstColumn, "first-column", "first column").keyed(),
    c(Action::LastColumn, "last-column", "last column").keyed(),
    c(Action::MoveLeft, "move-left", "move left").keyed(),
    c(Action::MoveDown, "move-down", "move down").keyed(),
    c(Action::MoveUp, "move-up", "move up").keyed(),
    c(Action::MoveRight, "move-right", "move right").keyed(),
    c(Action::InsertBelow, "new", "new task below").also(&["insert_below"]).args("[title]").text(),
    c(Action::InsertAbove, "new above", "new task above").also(&["insert_above"]).args("[title]").text(),
    c(Action::NewColumnAfter, "column", "new column after").also(&["new_column_after"]).args("[title]").text(),
    c(Action::NewColumnBefore, "column before", "new column before").also(&["new_column_before"]).args("[title]").text(),
    c(Action::Rename, "rename", "rename").args("[title]").text(),
    c(Action::RenameStart, "rename-start", "rename from the start").keyed(),
    c(Action::Change, "change", "retype the title").keyed(),
    c(Action::Delete, "delete", "delete").args("[count]"),
    c(Action::Yank, "yank", "copy").also(&["copy"]).args("[count]"),
    c(Action::PasteAfter, "paste", "paste after").also(&["paste_after"]).args("[count]"),
    c(Action::PasteBefore, "paste-before", "paste before").keyed(),
    c(Action::Visual, "visual", "start or stop selecting").keyed(),
    c(Action::Search, "search", "search").args("[text]").text(),
    c(Action::SearchNext, "search-next", "next match").keyed(),
    c(Action::SearchPrev, "search-prev", "previous match").keyed(),
    c(Action::Deselect, "deselect", "stop selecting or highlighting").keyed(),
    c(Action::Undo, "undo", "undo").args("[count]"),
    c(Action::Redo, "redo", "redo").args("[count]"),
    c(Action::Repeat, "repeat", "repeat the last change").keyed(),
    c(Action::Font, "font", "set the font").args("[family]").text(),
    c(Action::MonoFont, "mono-font", "set the command line's font").args("[family]").text(),
    c(Action::FontSize, "font-size", "set the text size in pixels").args("<pixels>").asks(),
    c(Action::Theme, "theme", "set the colour theme").args("<name>").asks(),
    c(Action::Color, "color", "set one of the theme's colours").args("<name> <#rrggbb>").asks(),
    c(Action::Config, "config", "edit your config").also(&["keymap", "edit_keymap"]).plain(),
    c(Action::Map, "map", "bind keys to a command").args("<keys> <command>").asks(),
    c(Action::Nmap, "nmap", "bind keys, without a selection").args("<keys> <command>").asks(),
    c(Action::Vmap, "vmap", "bind keys, with a selection").args("<keys> <command>").asks(),
    c(Action::Unmap, "unmap", "unbind keys").args("<keys>").asks(),
    c(Action::Nunmap, "nunmap", "unbind keys, without a selection").args("<keys>").asks(),
    c(Action::Vunmap, "vunmap", "unbind keys, with a selection").args("<keys>").asks(),
    c(Action::Keys, "keys", "use vim or standard keys").args("<vim|standard>").asks(),
    c(Action::Command, "command", "list and run commands").keyed(),
    c(Action::Install, "install", "install as an app").plain(),
    c(Action::Export, "export", "save your board to a file").plain(),
    c(Action::Import, "import", "load your board from a file").plain(),
    c(Action::Help, "help", "list keys").plain(),
];

/// The command called `name`, or that answers to it.
pub fn named(name: &str) -> Option<&'static Command> {
    modeline::commands::named(COMMANDS, name)
}

/// The command a line starts with, and what follows it. A subcommand is two words, like `new above`.
pub fn split(line: &str) -> Option<(&'static Command, Option<&str>)> {
    modeline::commands::split(COMMANDS, line)
}

pub fn of(action: Action) -> &'static Command {
    modeline::commands::of(COMMANDS, action)
}

/// The commands that fit what's typed so far, best first.
pub fn matching(typed: &str) -> Vec<&'static Command> {
    modeline::commands::matching(COMMANDS, typed, ())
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
    }

    #[test]
    fn old_names_and_subcommands_read() {
        let read = |line| split(line).map(|(c, rest)| (c.action, rest));
        assert_eq!(read("new Buy milk"), Some((Action::InsertBelow, Some("Buy milk"))));
        assert_eq!(read("new above"), Some((Action::InsertAbove, None)));
        assert_eq!(read("column before Later"), Some((Action::NewColumnBefore, Some("Later"))));
        assert_eq!(read("insert_below"), Some((Action::InsertBelow, None)), "as old keymaps wrote it");
        assert_eq!(read("edit_keymap"), Some((Action::Config, None)));
        assert_eq!(read("move_left"), Some((Action::MoveLeft, None)));
    }

    #[test]
    fn the_command_line_lists_what_you_would_type() {
        let names = |typed| matching(typed).iter().map(|c| c.name).collect::<Vec<_>>();
        assert!(names("").contains(&"new") && names("").contains(&"theme"));
        assert!(!names("").iter().any(|name| name.contains(' ') || *name == "down"), "subcommands and keys' commands wait");
        assert_eq!(names("new")[..2], ["new", "new above"]);
    }
}
