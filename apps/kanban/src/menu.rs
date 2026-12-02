//! What the right-click menu offers, which the command line also lists first. Pure.

use crate::commands::Action;

/// What was right-clicked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Task,
    Column,
    /// A column's "+ Add task" button.
    AddTask,
    /// The board around the columns, or its "+ Add column" button.
    Board,
}

/// The menu for `target`: what each line says and the command it runs. Paste is offered when there's
/// something to paste there: `tasks` or a `column`.
pub fn items(target: Target, tasks: bool, column: bool) -> Vec<(&'static str, Action)> {
    let all = match target {
        Target::Task => vec![
            ("Rename…", Action::Rename),
            ("New task below…", Action::InsertBelow),
            ("Copy", Action::Yank),
            ("Paste below", Action::PasteAfter),
            ("Move left", Action::MoveLeft),
            ("Move right", Action::MoveRight),
            ("Delete", Action::Delete),
        ],
        Target::Column => vec![
            ("Rename…", Action::Rename),
            ("New task…", Action::InsertBelow),
            ("New column after…", Action::NewColumnAfter),
            ("Copy", Action::Yank),
            ("Paste", Action::PasteAfter),
            ("Move left", Action::MoveLeft),
            ("Move right", Action::MoveRight),
            ("Delete", Action::Delete),
        ],
        Target::AddTask => vec![("New task…", Action::InsertBelow), ("Paste", Action::PasteAfter)],
        Target::Board => vec![("New column…", Action::NewColumnAfter), ("Paste", Action::PasteAfter), ("Undo", Action::Undo), ("Redo", Action::Redo), ("Edit config…", Action::Config)],
    };
    // Tasks go in a column, so on the board itself only a column pastes.
    let pastes = column || (tasks && target != Target::Board);
    all.into_iter().filter(|(_, action)| *action != Action::PasteAfter || pastes).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_shows_when_there_is_something_to_paste() {
        let has = |target, tasks, column| items(target, tasks, column).iter().any(|(_, action)| *action == Action::PasteAfter);
        assert!(!has(Target::Task, false, false) && has(Target::Task, true, false));
        assert!(has(Target::Board, false, true) && !has(Target::Board, true, false));
    }
}
