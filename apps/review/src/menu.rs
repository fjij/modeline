//! What the right-click menu offers for a row, which the command line also lists first. Pure.

use crate::commands::Action;
use crate::model::Transition;

/// What was right-clicked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// A PR in the inbox: a `notification`, or one a search found.
    InboxPr { notification: bool },
    /// A PR you've hidden, in the list of them.
    Hidden,
    /// A notification that isn't about a PR, like an issue.
    InboxOther,
    /// A search section's heading, or its folder's.
    Section,
    Folder,
    /// Any other inbox heading.
    Group,
    Title,
    /// The reviewers under a PR's title, and whether there are any.
    Reviewers { any: bool },
    Line,
    /// A comment: one you can edit, like the description or one of yours, or not. `resolved` says whether
    /// its thread is, for comments on the code. `dealt` says whether you've marked it viewed.
    Comment { editable: bool, resolved: Option<bool>, dealt: bool },
    File { dealt: bool },
    /// In the file tree: a file, a folder, or several rows selected, and whether what it stands for is all
    /// marked viewed.
    TreeFile { viewed: bool },
    TreeFolder { folded: bool, viewed: bool },
    TreeRows { viewed: bool },
    /// A thread listed under the review that raised it, and whether it's resolved.
    Raised { resolved: bool },
    Draft,
    /// Anything else in a PR.
    Other,
}

/// The menu for an inbox section's tab.
pub fn tab_items() -> Vec<(&'static str, Action)> {
    vec![("Edit search…", Action::EditSection), ("Move left", Action::TabLeft), ("Move right", Action::TabRight), ("New section…", Action::Section)]
}

/// The menu for `target`. `paste` adds pasting what was cut, where it can go. A PR's title offers the
/// `changes` it can make to where it stands.
pub fn items(target: Target, paste: bool, changes: &[Transition]) -> Vec<(&'static str, Action)> {
    let review = [("Approve", Action::Approve), ("Request changes…", Action::RequestChanges), ("Ask for a review…", Action::Request)];
    let pasting = [("Paste below", Action::Paste), ("Paste above", Action::PasteAbove)];
    let folder = ("New folder…", Action::Folder);
    let link = [("Open on GitHub", Action::Browse), ("Copy link", Action::Yank)];
    let viewed = |dealt: bool| (if dealt { "Mark not viewed" } else { "Mark viewed" }, Action::Done);
    let mut items = match target {
        Target::InboxPr { notification: true } => [vec![("Open", Action::Open)], link.to_vec(), review.to_vec(), vec![("Mark done", Action::Done)]].concat(),
        Target::InboxPr { notification: false } => {
            [vec![("Open", Action::Open)], link.to_vec(), review.to_vec(), vec![("Hide", Action::Done), folder]].concat()
        }
        Target::Hidden => [vec![("Open", Action::Open)], link.to_vec(), vec![("Show again", Action::Done)]].concat(),
        Target::InboxOther => [link.to_vec(), vec![("Mark done", Action::Done)]].concat(),
        Target::Section => vec![folder],
        Target::Folder => vec![("Rename…", Action::Comment), ("Hide with its PRs", Action::Done), folder],
        Target::Group => vec![],
        Target::Title => {
            let retitle = ("Change title…", Action::Retitle);
            let stand = changes.iter().filter_map(|to| match to {
                Transition::Ready => Some(("Mark ready for review", Action::Ready)),
                Transition::Draft => Some(("Convert to draft", Action::Draft)),
                Transition::Merge => Some(("Merge", Action::Merge)),
                Transition::Close => Some(("Close", Action::Close)),
                Transition::Reopen => Some(("Reopen", Action::Reopen)),
                // These are the ways a merge can go, not things to ask for.
                Transition::AutoMerge | Transition::Queue => None,
            });
            [review.to_vec(), vec![("Comment…", Action::Comment), retitle, ("Edit description…", Action::Edit)], stand.collect(), link.to_vec()].concat()
        }
        Target::Line => vec![("Comment…", Action::Comment), ("Copy", Action::Yank)],
        Target::Reviewers { any } => {
            let unrequest = any.then_some(("Take back a request…", Action::Unrequest));
            [vec![("Ask for a review…", Action::Request)], unrequest.into_iter().collect()].concat()
        }
        Target::Raised { resolved } => {
            vec![("Go to the comment", Action::Open), ("Reply…", Action::Reply), (if resolved { "Unresolve thread" } else { "Resolve thread" }, Action::Resolve)]
        }
        Target::Comment { editable, resolved, dealt } => {
            let edit = editable.then_some(("Edit…", Action::Edit));
            let resolve = resolved.map(|done| (if done { "Unresolve thread" } else { "Resolve thread" }, Action::Resolve));
            [edit.into_iter().collect(), vec![("Reply…", Action::Reply)], resolve.into_iter().collect(), vec![viewed(dealt), ("Copy", Action::Yank)]].concat()
        }
        Target::File { dealt } => vec![viewed(dealt), ("Copy path", Action::Yank)],
        Target::TreeFile { viewed: seen } => vec![("Go to the file", Action::Open), viewed(seen), ("Copy path", Action::Yank)],
        Target::TreeFolder { folded, viewed: seen } => vec![(if folded { "Unfold" } else { "Fold" }, Action::Fold), viewed(seen), ("Copy path", Action::Yank)],
        Target::TreeRows { viewed: seen } => vec![viewed(seen), ("Copy paths", Action::Yank)],
        Target::Draft => vec![("Edit", Action::Open), ("Delete", Action::Done)],
        Target::Other => vec![("Copy", Action::Yank)],
    };
    if paste && matches!(target, Target::InboxPr { notification: false } | Target::Section | Target::Folder) {
        items.extend(pasting);
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_what_fits_the_row() {
        let labels = |target, paste| -> Vec<&str> { items(target, paste, &[]).iter().map(|(label, _)| *label).collect() };
        assert_eq!(labels(Target::InboxOther, true), ["Open on GitHub", "Copy link", "Mark done"]);
        assert!(labels(Target::InboxPr { notification: false }, true).contains(&"Paste below"));
        assert!(!labels(Target::InboxPr { notification: false }, false).contains(&"Paste below"));
        assert!(!labels(Target::InboxPr { notification: true }, true).contains(&"Paste below"), "notifications can't be arranged");
        assert_eq!(labels(Target::Draft, false), ["Edit", "Delete"]);
        let theirs = Target::Comment { editable: false, resolved: Some(true), dealt: true };
        assert_eq!(labels(theirs, false), ["Reply…", "Unresolve thread", "Mark not viewed", "Copy"]);
        assert_eq!(labels(Target::Raised { resolved: false }, false), ["Go to the comment", "Reply…", "Resolve thread"]);
        assert_eq!(labels(Target::Reviewers { any: false }, false), ["Ask for a review…"]);
        assert_eq!(labels(Target::Reviewers { any: true }, false), ["Ask for a review…", "Take back a request…"]);
        assert_eq!(labels(Target::TreeFile { viewed: true }, false), ["Go to the file", "Mark not viewed", "Copy path"]);
        assert_eq!(labels(Target::TreeFolder { folded: true, viewed: false }, false), ["Unfold", "Mark viewed", "Copy path"]);
        assert_eq!(labels(Target::TreeRows { viewed: false }, false), ["Mark viewed", "Copy paths"]);
        let mine = Target::Comment { editable: true, resolved: None, dealt: false };
        assert_eq!(labels(mine, false), ["Edit…", "Reply…", "Mark viewed", "Copy"]);
        let title: Vec<&str> = items(Target::Title, false, &[Transition::Ready]).iter().map(|(label, _)| *label).collect();
        assert!(title.contains(&"Mark ready for review") && !title.contains(&"Convert to draft"));
    }
}
