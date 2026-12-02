use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub columns: Vec<Column>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Column {
    /// Identity for animations. Not saved: each load gets fresh ids.
    #[serde(skip, default = "new_id")]
    pub id: u64,
    pub title: String,
    pub tasks: Vec<Task>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    #[serde(skip, default = "new_id")]
    pub id: u64,
    pub title: String,
}

fn new_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Column {
    pub fn new(title: String) -> Self {
        Column { id: new_id(), title, tasks: vec![] }
    }

    /// A copy with new ids, for pasting.
    fn renewed(&self) -> Self {
        Column { id: new_id(), title: self.title.clone(), tasks: self.tasks.iter().map(Task::renewed).collect() }
    }
}

impl Task {
    pub fn new(title: String) -> Self {
        Task { id: new_id(), title }
    }

    fn renewed(&self) -> Self {
        Task::new(self.title.clone())
    }
}

/// A column or task, by index. As a drop position, the last index is an insertion point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    Column(usize),
    Task(usize, usize),
}

/// What a command acts on: a whole column, or a run of tasks in one column.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Column(usize),
    Tasks(usize, Range<usize>),
}

/// Register contents for delete, yank and paste.
#[derive(Clone, Debug, PartialEq)]
pub enum Clip {
    Column(Column),
    Tasks(Vec<Task>),
}

impl Default for Board {
    fn default() -> Self {
        Board { columns: ["Todo", "Doing", "Done"].map(|t| Column::new(t.into())).into() }
    }
}

impl Board {
    pub fn insert_column(&mut self, at: usize, title: String) {
        self.columns.insert(at, Column::new(title));
    }

    pub fn insert_task(&mut self, col: usize, at: usize, title: String) {
        self.columns[col].tasks.insert(at, Task::new(title));
    }

    pub fn rename(&mut self, item: Item, title: String) {
        match item {
            Item::Column(c) => self.columns[c].title = title,
            Item::Task(c, i) => self.columns[c].tasks[i].title = title,
        }
    }

    pub fn copy(&self, target: &Target) -> Clip {
        match target {
            Target::Column(c) => Clip::Column(self.columns[*c].clone()),
            Target::Tasks(c, r) => Clip::Tasks(self.columns[*c].tasks[r.clone()].to_vec()),
        }
    }

    pub fn cut(&mut self, target: &Target) -> Clip {
        match target {
            Target::Column(c) => Clip::Column(self.columns.remove(*c)),
            Target::Tasks(c, r) => Clip::Tasks(self.columns[*c].tasks.drain(r.clone()).collect()),
        }
    }

    /// Pastes `times` copies of `clip` after or before `cursor`, like vim's p and P.
    /// Tasks pasted on a column header go to the top of that column. Returns the first pasted item.
    pub fn paste(&mut self, clip: &Clip, cursor: Item, after: bool, times: usize) -> Item {
        match (clip, cursor) {
            (Clip::Tasks(tasks), Item::Column(c) | Item::Task(c, _)) => {
                let at = match cursor {
                    Item::Task(_, i) => i + usize::from(after),
                    Item::Column(_) => 0,
                };
                let copies = tasks.iter().cycle().take(tasks.len() * times).map(Task::renewed);
                self.columns[c].tasks.splice(at..at, copies);
                Item::Task(c, at)
            }
            (Clip::Column(column), Item::Column(c) | Item::Task(c, _)) => {
                let at = c + usize::from(after);
                self.columns.splice(at..at, (0..times).map(|_| column.renewed()));
                Item::Column(at)
            }
        }
    }

    /// Moves a column. `to` is an insertion index as displayed before the move. Returns the column's new index.
    pub fn move_column(&mut self, from: usize, to: usize) -> usize {
        let column = self.columns.remove(from);
        let to = if to > from { to - 1 } else { to };
        self.columns.insert(to, column);
        to
    }

    /// Moves a task. `to.1` is an insertion index into the target column as displayed before the move.
    /// Returns the task's new index in the target column.
    pub fn move_task(&mut self, from: (usize, usize), to: (usize, usize)) -> usize {
        let task = self.columns[from.0].tasks.remove(from.1);
        let idx = if from.0 == to.0 && to.1 > from.1 { to.1 - 1 } else { to.1 };
        self.columns[to.0].tasks.insert(idx, task);
        idx
    }

    /// Moves a run of tasks. `to` is an insertion index into `to_col` after the run is removed.
    /// Returns the run's new range.
    pub fn move_tasks(&mut self, col: usize, range: Range<usize>, to_col: usize, to: usize) -> Range<usize> {
        let moved: Vec<Task> = self.columns[col].tasks.drain(range).collect();
        let n = moved.len();
        self.columns[to_col].tasks.splice(to..to, moved);
        to..to + n
    }
}

#[cfg(test)]
pub fn board(columns: &[&[&str]]) -> Board {
    Board {
        columns: columns
            .iter()
            .enumerate()
            .map(|(c, tasks)| Column {
                tasks: tasks.iter().map(|t| Task::new(t.to_string())).collect(),
                ..Column::new(c.to_string())
            })
            .collect(),
    }
}

#[cfg(test)]
pub fn titles(b: &Board) -> Vec<Vec<&str>> {
    b.columns.iter().map(|c| c.tasks.iter().map(|t| t.title.as_str()).collect()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_task_down_within_column() {
        let mut b = board(&[&["a", "b", "c"]]);
        assert_eq!(b.move_task((0, 0), (0, 2)), 1);
        assert_eq!(titles(&b), [["b", "a", "c"]]);
    }

    #[test]
    fn move_task_up_within_column() {
        let mut b = board(&[&["a", "b", "c"]]);
        assert_eq!(b.move_task((0, 2), (0, 0)), 0);
        assert_eq!(titles(&b), [["c", "a", "b"]]);
    }

    #[test]
    fn move_task_across_columns() {
        let mut b = board(&[&["a", "b"], &["x"]]);
        assert_eq!(b.move_task((0, 1), (1, 1)), 1);
        assert_eq!(titles(&b), [vec!["a"], vec!["x", "b"]]);
    }

    #[test]
    fn move_column_right() {
        let mut b = board(&[&["a"], &["b"], &["c"]]);
        assert_eq!(b.move_column(0, 2), 1);
        assert_eq!(titles(&b), [["b"], ["a"], ["c"]]);
    }

    #[test]
    fn move_tasks_moves_a_run() {
        let mut b = board(&[&["a", "b", "c"], &["x"]]);
        assert_eq!(b.move_tasks(0, 1..3, 1, 0), 0..2);
        assert_eq!(titles(&b), [vec!["a"], vec!["b", "c", "x"]]);
    }

    #[test]
    fn cut_then_paste_tasks() {
        let mut b = board(&[&["a", "b", "c"]]);
        let clip = b.cut(&Target::Tasks(0, 0..2));
        assert_eq!(b.paste(&clip, Item::Task(0, 0), true, 2), Item::Task(0, 1));
        assert_eq!(titles(&b), [["c", "a", "b", "a", "b"]]);
        assert_eq!(b.paste(&clip, Item::Column(0), false, 1), Item::Task(0, 0));
        assert_eq!(titles(&b)[0][..3], ["a", "b", "c"]);
    }

    #[test]
    fn a_saved_board_loads_and_saves_the_same() {
        // As boards have been saved in the browser all along: ids aren't kept.
        let saved = r#"{"columns":[{"title":"Todo","tasks":[{"title":"Write it"},{"title":"Ship \"it\""}]},{"title":"Done","tasks":[]}]}"#;
        let board: Board = serde_json::from_str(saved).unwrap();
        assert_eq!(board.columns.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Todo", "Done"]);
        assert_eq!(titles(&board), [vec!["Write it", "Ship \"it\""], vec![]]);
        assert_eq!(serde_json::to_string(&board).unwrap(), saved);
    }

    #[test]
    fn paste_column_before() {
        let mut b = board(&[&["a"], &["b"]]);
        let clip = b.copy(&Target::Column(1));
        assert_eq!(b.paste(&clip, Item::Task(0, 0), false, 1), Item::Column(0));
        assert_eq!(titles(&b), [["b"], ["a"], ["b"]]);
    }
}
