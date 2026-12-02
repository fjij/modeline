//! Vim-style navigation. Pure functions over the board, the cursor and the visual anchor.

use std::ops::Range;

use crate::commands::Action;
use crate::model::{Board, Item, Target};

pub fn column(item: Item) -> usize {
    match item {
        Item::Column(c) | Item::Task(c, _) => c,
    }
}

/// Points `item` at something that exists: the nearest task, else its column, else nothing.
pub fn clamp(board: &Board, item: Item) -> Option<Item> {
    let c = column(item).min(board.columns.len().checked_sub(1)?);
    let last_task = board.columns[c].tasks.len().checked_sub(1);
    Some(match (item, last_task) {
        (Item::Task(_, i), Some(last)) => Item::Task(c, i.min(last)),
        _ => Item::Column(c),
    })
}

/// What a command acts on: the column if its header is the cursor, else the visual range
/// between `anchor` and the cursor, else `count` tasks starting at the cursor (like 3dd).
pub fn target(board: &Board, cursor: Item, anchor: Option<usize>, count: usize) -> Target {
    match cursor {
        Item::Column(c) => Target::Column(c),
        Item::Task(c, i) => Target::Tasks(
            c,
            match anchor {
                Some(a) => a.min(i)..a.max(i) + 1,
                None => i..(i + count.max(1)).min(board.columns[c].tasks.len()),
            },
        ),
    }
}

/// The first item of a target, where the cursor lands after acting on it.
pub fn first(target: &Target) -> Item {
    match target {
        Target::Column(c) => Item::Column(*c),
        Target::Tasks(c, r) => Item::Task(*c, r.start),
    }
}

/// The cursor after a motion, or None if `action` isn't one. `count` repeats the motion,
/// except for first/last task where it picks the nth task, like vim's 3G.
pub fn motion(board: &Board, cursor: Item, action: Action, count: Option<usize>) -> Option<Item> {
    let c = column(cursor);
    let target = match action {
        Action::FirstTask => Item::Task(c, count.map_or(0, |n| n - 1)),
        Action::LastTask => Item::Task(c, count.map_or(usize::MAX, |n| n - 1)),
        Action::FirstColumn => same_row(cursor, 0),
        Action::LastColumn => same_row(cursor, board.columns.len().saturating_sub(1)),
        Action::SelectLeft | Action::SelectDown | Action::SelectUp | Action::SelectRight => {
            return (0..count.unwrap_or(1)).try_fold(cursor, |item, _| step(board, item, action));
        }
        _ => return None,
    };
    clamp(board, target)
}

/// Steps down can land on "+ Add task", and steps right past the last column on "+ Add column".
/// Sideways steps keep to tasks and headers, unless they start from "+ Add task".
fn step(board: &Board, item: Item, action: Action) -> Option<Item> {
    let cols = board.columns.len();
    let sideways = |c: usize| match item {
        _ if c == cols => Item::Column(cols),
        Item::Task(..) if is_add(board, item) => Item::Task(c, board.columns[c].tasks.len()),
        _ => clamp(board, same_row(item, c)).unwrap_or(Item::Column(cols)),
    };
    Some(match (action, item) {
        (Action::SelectLeft, _) => sideways(column(item).saturating_sub(1)),
        (Action::SelectRight, _) => sideways((column(item) + 1).min(cols)),
        (Action::SelectDown, Item::Column(c)) => clamp_to_add(board, Item::Task(c, 0)),
        (Action::SelectDown, Item::Task(c, i)) => clamp_to_add(board, Item::Task(c, i + 1)),
        (Action::SelectUp, Item::Task(c, 0) | Item::Column(c)) => clamp_to_add(board, Item::Column(c)),
        (Action::SelectUp, Item::Task(c, i)) => Item::Task(c, i - 1),
        _ => return None,
    })
}

/// Like `clamp`, but an index may be one past the end: the "+ Add task" or "+ Add column" button.
fn clamp_to_add(board: &Board, item: Item) -> Item {
    let cols = board.columns.len();
    match item {
        Item::Task(c, i) if c < cols => Item::Task(c, i.min(board.columns[c].tasks.len())),
        Item::Column(c) | Item::Task(c, _) => Item::Column(c.min(cols)),
    }
}

/// Whether `item` is a "+ Add" button rather than a task or column.
pub fn is_add(board: &Board, item: Item) -> bool {
    match item {
        Item::Column(c) => c == board.columns.len(),
        Item::Task(c, i) => i == board.columns[c].tasks.len(),
    }
}

/// `item`'s row (header or task index) in column `c`.
fn same_row(item: Item, c: usize) -> Item {
    match item {
        Item::Column(_) => Item::Column(c),
        Item::Task(_, i) => Item::Task(c, i),
    }
}

pub fn is_move(action: Action) -> bool {
    matches!(action, Action::MoveLeft | Action::MoveDown | Action::MoveUp | Action::MoveRight)
}

/// Moves a column or run of tasks one step and returns where it ended up. Moves past an edge do nothing.
pub fn move_target(board: &mut Board, target: Target, action: Action) -> Target {
    let cols = board.columns.len();
    let len = |c: usize| board.columns[c].tasks.len();
    match (action, target) {
        (Action::MoveLeft, Target::Column(c)) if c > 0 => Target::Column(board.move_column(c, c - 1)),
        (Action::MoveRight, Target::Column(c)) if c + 1 < cols => Target::Column(board.move_column(c, c + 2)),
        (Action::MoveLeft, Target::Tasks(c, r)) if c > 0 => {
            let to = r.start.min(len(c - 1));
            Target::Tasks(c - 1, board.move_tasks(c, r, c - 1, to))
        }
        (Action::MoveRight, Target::Tasks(c, r)) if c + 1 < cols => {
            let to = r.start.min(len(c + 1));
            Target::Tasks(c + 1, board.move_tasks(c, r, c + 1, to))
        }
        (Action::MoveUp, Target::Tasks(c, r)) if r.start > 0 => {
            let to = r.start - 1;
            Target::Tasks(c, board.move_tasks(c, r, c, to))
        }
        (Action::MoveDown, Target::Tasks(c, r)) if r.end < len(c) => {
            let to = r.start + 1;
            Target::Tasks(c, board.move_tasks(c, r, c, to))
        }
        (_, target) => target,
    }
}

/// The next task after `from` in reading order (down each column, left to right), wrapping around,
/// whose title contains `query`, ignoring case.
pub fn search(board: &Board, from: Option<Item>, query: &str, forward: bool) -> Option<Item> {
    let query = query.to_lowercase();
    let tasks: Vec<(usize, usize)> = board
        .columns
        .iter()
        .enumerate()
        .flat_map(|(c, col)| (0..col.tasks.len()).map(move |i| (c, i)))
        .collect();
    let n = tasks.len();
    let pos = match from {
        Some(Item::Task(c, i)) => tasks.iter().position(|&t| t == (c, i)),
        _ => None,
    };
    let start = match (pos, forward) {
        (Some(p), true) => p + 1,
        (Some(p), false) => p + n - 1,
        (None, true) => 0,
        (None, false) => n.saturating_sub(1),
    };
    (0..n)
        .map(|k| if forward { (start + k) % n } else { (start + n - k) % n })
        .map(|j| tasks[j])
        .find(|&(c, i)| board.columns[c].tasks[i].title.to_lowercase().contains(&query))
        .map(|(c, i)| Item::Task(c, i))
}

/// Where `query` appears in `text`, ignoring case, as byte ranges that don't overlap.
pub fn matches(text: &str, query: &str) -> Vec<Range<usize>> {
    let same = |a: char, b: char| a.to_lowercase().eq(b.to_lowercase());
    let mut found = Vec::new();
    let mut from = 0;
    for (start, _) in text.char_indices() {
        if start < from || query.is_empty() {
            continue;
        }
        let mut rest = text[start..].char_indices();
        let matched = query.chars().all(|q| rest.next().is_some_and(|(_, c)| same(c, q)));
        if matched {
            from = rest.next().map_or(text.len(), |(i, _)| start + i);
            found.push(start..from);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{board, titles};

    #[test]
    fn j_and_k_pass_through_the_header() {
        let b = board(&[&["a", "b"]]);
        assert_eq!(motion(&b, Item::Column(0), Action::SelectDown, None), Some(Item::Task(0, 0)));
        assert_eq!(motion(&b, Item::Task(0, 1), Action::SelectDown, None), Some(Item::Task(0, 2)), "onto + Add task");
        assert_eq!(motion(&b, Item::Task(0, 2), Action::SelectDown, None), Some(Item::Task(0, 2)));
        assert_eq!(motion(&b, Item::Task(0, 0), Action::SelectUp, None), Some(Item::Column(0)));
    }

    #[test]
    fn l_clamps_to_shorter_and_empty_columns() {
        let b = board(&[&["a", "b", "c"], &["x"], &[]]);
        assert_eq!(motion(&b, Item::Task(0, 2), Action::SelectRight, None), Some(Item::Task(1, 0)));
        assert_eq!(motion(&b, Item::Task(1, 0), Action::SelectRight, None), Some(Item::Column(2)));
        assert_eq!(motion(&b, Item::Column(2), Action::SelectRight, None), Some(Item::Column(3)), "onto + Add column");
        assert_eq!(motion(&b, Item::Column(3), Action::SelectDown, None), Some(Item::Column(3)));
        assert_eq!(motion(&b, Item::Column(3), Action::SelectLeft, None), Some(Item::Column(2)));
        assert_eq!(motion(&b, Item::Task(0, 3), Action::SelectRight, None), Some(Item::Task(1, 1)), "+ Add task to + Add task");
    }

    #[test]
    fn counts_repeat_motions_and_pick_rows() {
        let b = board(&[&["a", "b", "c", "d"]]);
        assert_eq!(motion(&b, Item::Column(0), Action::SelectDown, Some(3)), Some(Item::Task(0, 2)));
        assert_eq!(motion(&b, Item::Task(0, 0), Action::LastTask, Some(2)), Some(Item::Task(0, 1)));
        assert_eq!(motion(&b, Item::Task(0, 0), Action::LastTask, None), Some(Item::Task(0, 3)));
    }

    #[test]
    fn target_uses_visual_range_or_count() {
        let b = board(&[&["a", "b", "c", "d"]]);
        assert_eq!(target(&b, Item::Task(0, 1), Some(3), 1), Target::Tasks(0, 1..4));
        assert_eq!(target(&b, Item::Task(0, 2), None, 5), Target::Tasks(0, 2..4));
        assert_eq!(target(&b, Item::Column(0), None, 5), Target::Column(0));
    }

    #[test]
    fn move_block_down_and_across() {
        let mut b = board(&[&["a", "b", "c"], &["x"]]);
        let t = move_target(&mut b, Target::Tasks(0, 0..2), Action::MoveDown);
        assert_eq!(t, Target::Tasks(0, 1..3));
        assert_eq!(titles(&b), [vec!["c", "a", "b"], vec!["x"]]);
        let t = move_target(&mut b, t, Action::MoveDown);
        assert_eq!(t, Target::Tasks(0, 1..3), "stops at the bottom");
        let t = move_target(&mut b, t, Action::MoveRight);
        assert_eq!(t, Target::Tasks(1, 1..3));
        assert_eq!(titles(&b), [vec!["c"], vec!["x", "a", "b"]]);
    }

    #[test]
    fn matches_ignore_case_and_dont_overlap() {
        assert_eq!(matches("Bug bugaboo", "bug"), [0..3, 4..7]);
        assert_eq!(matches("aaa", "aa"), [0..2]);
        assert_eq!(matches("ÉtÉ", "é"), [0..2, 3..5]);
        assert_eq!(matches("abc", ""), []);
    }

    #[test]
    fn search_wraps_both_ways() {
        let b = board(&[&["fix bug", "write"], &["Bug report"]]);
        assert_eq!(search(&b, Some(Item::Task(0, 0)), "bug", true), Some(Item::Task(1, 0)));
        assert_eq!(search(&b, Some(Item::Task(1, 0)), "bug", true), Some(Item::Task(0, 0)));
        assert_eq!(search(&b, Some(Item::Task(0, 0)), "bug", false), Some(Item::Task(1, 0)));
        assert_eq!(search(&b, None, "nope", true), None);
    }
}
