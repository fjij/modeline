//! What the right-click menu offers for a row or a card, which the command line also lists first. Pure.

use crate::commands::Action;
use crate::model::Grouping;
use crate::view::Field;

/// What was right-clicked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// An issue's row in the list or card on the board, or an open issue's title. One that's `new` isn't
    /// written yet.
    Issue { open: bool, new: bool },
    /// A board's column, where it has no card.
    Column,
    /// A heading that folds: a group's, a comment's author.
    Heading,
    Field(Field),
    /// A comment you've written and not sent yet.
    Draft,
    /// The box a new comment starts in.
    Compose,
    /// Anything else in an issue.
    Other,
}

/// A line of the menu: what it says, the command it runs, and what follows the command's name, if anything.
pub type Item = (String, Action, &'static str);

/// The menu for a view's tab: what can be done to the view, then how it shows, with a tick by how it shows
/// now: as a board or a list, and grouped by `group`.
pub fn tab_items(board: bool, group: Grouping) -> Vec<Item> {
    // A tick, or the room one takes, so the choices line up.
    let ticked = |on: bool, label: &str| format!("{} {label}", if on { "✓" } else { "\u{2003}" });
    let plain = |label: &str, action: Action| (label.to_string(), action, "");
    let layouts = [(false, "List", "list"), (true, "Board", "board")].map(|(is, label, arg)| (ticked(board == is, label), Action::Layout, arg));
    let groups = [(Grouping::Status, "Status", "status"), (Grouping::Sprint, "Sprint", "sprint"), (Grouping::Assignee, "Assignee", "assignee"), (Grouping::None, "None", "none")]
        .map(|(is, label, arg)| (ticked(group == is, label), Action::Group, arg));
    let view = [
        plain("Edit the filter…", Action::EditView),
        plain("Rename…", Action::Rename),
        plain("Move left", Action::TabLeft),
        plain("Move right", Action::TabRight),
        plain("Remove", Action::Done),
        plain("Add a view…", Action::View),
    ];
    view.into_iter().chain(layouts).chain(groups).collect()
}

/// What the choices `action` offers in a menu are choices of, to head them with: a view's layout, or how
/// it's grouped.
pub fn heading(action: Action) -> &'static str {
    match action {
        Action::Layout => "Layout",
        Action::Group => "Group by",
        _ => "",
    }
}

/// The menu for `target`.
pub fn items(target: Target) -> Vec<(&'static str, Action)> {
    let edits = [
        ("Move to a status…", Action::Status),
        ("Move to the next status", Action::StatusNext),
        ("Move to the previous status", Action::StatusPrev),
        ("Assign…", Action::Assign),
        ("Move to a sprint…", Action::Sprint),
        ("Set the priority…", Action::Priority),
        ("Change labels…", Action::Labels),
        ("Comment…", Action::Comment),
    ];
    let link = [("Open in Jira", Action::Browse), ("Copy link", Action::Yank)];
    let new = ("New issue…", Action::New);
    // What only an issue that isn't written yet can have changed.
    let unwritten = [("Change summary…", Action::Summary), ("Change type…", Action::Kind), ("Write description…", Action::Describe)];
    match target {
        Target::Issue { open: false, .. } => [vec![("Open", Action::Open)], edits.to_vec(), link.to_vec(), vec![new]].concat(),
        Target::Issue { open: true, new: true } => [unwritten.to_vec(), edits.to_vec(), vec![("Remove", Action::Done)]].concat(),
        Target::Issue { open: true, new: false } => [edits.to_vec(), link.to_vec()].concat(),
        Target::Heading => vec![("Fold or unfold", Action::Fold), new],
        Target::Column => vec![new],
        Target::Field(field) => {
            let edit = match field {
                Field::Status => vec![edits[0], edits[1], edits[2]],
                Field::Assignee => vec![edits[3], ("Unassign", Action::Unassign)],
                Field::Sprint => vec![edits[4]],
                Field::Priority => vec![edits[5]],
                Field::Labels => vec![edits[6]],
                Field::Components => vec![("Change components…", Action::Components)],
                Field::Versions => vec![("Change fix versions…", Action::Versions)],
                Field::Parent => vec![("Open", Action::Open)],
                Field::Reporter | Field::Points | Field::Created | Field::Updated => vec![],
            };
            [edit, vec![("Copy", Action::Yank)]].concat()
        }
        Target::Draft => vec![("Edit", Action::Open), ("Delete", Action::Done)],
        Target::Compose => vec![("Comment…", Action::Comment)],
        Target::Other => vec![("Copy", Action::Yank)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_what_fits_the_row() {
        let labels = |target| -> Vec<&str> { items(target).iter().map(|(label, _)| *label).collect() };
        assert_eq!(labels(Target::Issue { open: false, new: false })[0], "Open");
        assert!(!labels(Target::Issue { open: true, new: false }).contains(&"Open"));
        assert_eq!(labels(Target::Issue { open: true, new: true })[0], "Change summary…");
        assert_eq!((labels(Target::Column), labels(Target::Heading)), (vec!["New issue…"], vec!["Fold or unfold", "New issue…"]));
        assert_eq!(labels(Target::Field(Field::Assignee)), ["Assign…", "Unassign", "Copy"]);
        assert_eq!(labels(Target::Field(Field::Created)), ["Copy"]);
        assert_eq!(labels(Target::Draft), ["Edit", "Delete"]);
        let tab: Vec<(String, &str)> = tab_items(true, Grouping::Sprint).into_iter().map(|(label, _, arg)| (label, arg)).collect();
        assert_eq!(tab[0], ("Edit the filter…".to_string(), ""));
        let ticked: Vec<&str> = tab.iter().filter(|(label, _)| label.starts_with('✓')).map(|(_, arg)| *arg).collect();
        assert_eq!(ticked, ["board", "sprint"], "how the view shows now is ticked");
    }
}
