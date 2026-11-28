//! Pure geometry: where everything on the board goes, in board coordinates. Shared by drawing and hit testing.

use crate::model::{Board, Item};

pub const FONT: &str = "14px system-ui, -apple-system, sans-serif";
pub const BOLD_FONT: &str = "600 14px system-ui, -apple-system, sans-serif";

pub const COL_W: f64 = 272.0;
pub const GAP: f64 = 12.0;
pub const COL_PAD: f64 = 8.0;
pub const CARD_GAP: f64 = 8.0;
pub const CARD_PAD_X: f64 = 10.0;
pub const CARD_PAD_Y: f64 = 8.0;
pub const LINE_H: f64 = 20.0;
/// Height of headers, single-line cards and "add" buttons.
pub const ROW_H: f64 = LINE_H + 2.0 * CARD_PAD_Y;
const DELETE_SIZE: f64 = 20.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn contains(&self, (x, y): (f64, f64)) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    ColumnHeader(usize),
    DeleteColumn(usize),
    Task(usize, usize),
    DeleteTask(usize, usize),
    AddTask(usize),
    AddColumn,
}

#[derive(Clone)]
pub struct TaskBox {
    pub rect: Rect,
    pub lines: Vec<String>,
    /// Below 1 while fading in or out.
    pub alpha: f64,
}

#[derive(Clone)]
pub struct ColumnBox {
    pub rect: Rect,
    pub header: Rect,
    pub title: String,
    pub tasks: Vec<TaskBox>,
    pub add: Rect,
    pub alpha: f64,
}

#[derive(Clone, Default)]
pub struct Layout {
    pub columns: Vec<ColumnBox>,
    pub add_column: Rect,
    /// Room left for an item being inserted, where the editor goes.
    pub gap: Option<Rect>,
    pub width: f64,
    pub height: f64,
}

/// `gap` leaves room for a new item at that insertion point.
/// `measure(font, text)` returns the rendered width of `text`.
pub fn layout(board: &Board, gap: Option<Item>, measure: &dyn Fn(&str, &str) -> f64) -> Layout {
    let inner_w = COL_W - 2.0 * COL_PAD;
    let text_w = inner_w - 2.0 * CARD_PAD_X - DELETE_SIZE;
    let regular = |text: &str| measure(FONT, text);
    let bold = |text: &str| measure(BOLD_FONT, text);

    let mut columns = Vec::new();
    let mut gap_rect = None;
    let mut x = GAP;
    for c in 0..=board.columns.len() {
        if gap == Some(Item::Column(c)) {
            gap_rect = Some(Rect { x, y: GAP, w: COL_W, h: ROW_H });
            x += COL_W + GAP;
        }
        let Some(col) = board.columns.get(c) else { break };
        let header = Rect { x: x + COL_PAD, y: GAP, w: inner_w, h: ROW_H };
        let mut y = header.y + header.h;
        let mut tasks = Vec::new();
        for i in 0..=col.tasks.len() {
            if gap == Some(Item::Task(c, i)) {
                gap_rect = Some(Rect { x: x + COL_PAD, y, w: inner_w, h: ROW_H });
                y += ROW_H + CARD_GAP;
            }
            let Some(task) = col.tasks.get(i) else { break };
            let lines = wrap(&task.title, text_w, &regular);
            let rect = Rect { x: x + COL_PAD, y, w: inner_w, h: lines.len() as f64 * LINE_H + 2.0 * CARD_PAD_Y };
            y += rect.h + CARD_GAP;
            tasks.push(TaskBox { rect, lines, alpha: 1.0 });
        }
        let add = Rect { x: x + COL_PAD, y, w: inner_w, h: ROW_H };
        columns.push(ColumnBox {
            rect: Rect { x, y: GAP, w: COL_W, h: add.y + add.h + COL_PAD - GAP },
            header,
            title: truncate(&col.title, text_w, &bold),
            tasks,
            add,
            alpha: 1.0,
        });
        x += COL_W + GAP;
    }

    let add_column = Rect { x, y: GAP, w: COL_W, h: ROW_H };
    let height = columns.iter().map(|c| c.rect.y + c.rect.h).fold(add_column.y + add_column.h, f64::max) + GAP;
    Layout { columns, add_column, gap: gap_rect, width: x + COL_W + GAP, height }
}

/// The "×" button in the top-right corner of a card or header.
pub fn delete_rect(r: Rect) -> Rect {
    let inset = (ROW_H - DELETE_SIZE) / 2.0;
    Rect { x: r.x + r.w - DELETE_SIZE - inset, y: r.y + inset, w: DELETE_SIZE, h: DELETE_SIZE }
}

pub fn hit(l: &Layout, p: (f64, f64)) -> Option<Hit> {
    if l.add_column.contains(p) {
        return Some(Hit::AddColumn);
    }
    let (c, col) = l.columns.iter().enumerate().find(|(_, col)| col.rect.contains(p))?;
    if col.header.contains(p) {
        return Some(if delete_rect(col.header).contains(p) { Hit::DeleteColumn(c) } else { Hit::ColumnHeader(c) });
    }
    if col.add.contains(p) {
        return Some(Hit::AddTask(c));
    }
    let (i, task) = col.tasks.iter().enumerate().find(|(_, t)| t.rect.contains(p))?;
    Some(if delete_rect(task.rect).contains(p) { Hit::DeleteTask(c, i) } else { Hit::Task(c, i) })
}

/// The rect that stands for an item: a task's card or a column's header.
/// An index one past the end is that list's "+ Add" button.
pub fn item_rect(l: &Layout, item: Item) -> Rect {
    match item {
        Item::Column(c) => l.columns.get(c).map_or(l.add_column, |col| col.header),
        Item::Task(c, i) => l.columns[c].tasks.get(i).map_or(l.columns[c].add, |task| task.rect),
    }
}

/// Where a dragged task would land, as an insertion point.
pub fn task_drop_target(l: &Layout, (x, y): (f64, f64)) -> Option<Item> {
    let c = l.columns.iter().position(|col| x >= col.rect.x - GAP / 2.0 && x < col.rect.x + col.rect.w + GAP / 2.0)?;
    let i = l.columns[c].tasks.iter().take_while(|t| t.rect.y + t.rect.h / 2.0 < y).count();
    Some(Item::Task(c, i))
}

/// Where a dragged column would land, as an insertion point.
pub fn column_drop_target(l: &Layout, x: f64) -> Item {
    Item::Column(l.columns.iter().take_while(|col| col.rect.x + col.rect.w / 2.0 < x).count())
}

fn wrap(text: &str, max_w: f64, measure: &dyn Fn(&str) -> f64) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if !line.is_empty() && measure(&candidate) > max_w {
            lines.push(std::mem::replace(&mut line, word.to_string()));
        } else {
            line = candidate;
        }
    }
    lines.push(line);
    // A single word can still be too wide.
    lines.iter().map(|l| truncate(l, max_w, measure)).collect()
}

fn truncate(text: &str, max_w: f64, measure: &dyn Fn(&str) -> f64) -> String {
    if measure(text) <= max_w {
        return text.to_string();
    }
    let mut s = text.to_string();
    while !s.is_empty() && measure(&format!("{s}…")) > max_w {
        s.pop();
    }
    format!("{s}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> f64 {
        s.chars().count() as f64
    }

    #[test]
    fn wrap_breaks_on_words() {
        assert_eq!(wrap("aa bb cc", 5.0, &chars), vec!["aa bb", "cc"]);
    }

    #[test]
    fn wrap_truncates_long_words() {
        assert_eq!(wrap("abcdefgh", 5.0, &chars), vec!["abcd…"]);
    }
}
