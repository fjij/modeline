//! Eases what's drawn toward the layout: items slide to new spots, new ones fade in, deleted ones fade out.
//! Items are matched across layouts by id, so it doesn't matter how the board changed.

use std::collections::HashMap;

use crate::layout::{ColumnBox, Layout, Rect, TaskBox};
use crate::model::Board;

/// Time constant of a slide in ms. Items cover 95% of the way in three times this.
const SLIDE_MS: f64 = 40.0;
const FADE_MS: f64 = 120.0;

/// A deleted item, drawn fading out where it last was.
pub enum Ghost {
    Column(ColumnBox),
    Task(TaskBox),
}

#[derive(Default)]
pub struct Anim {
    /// What was drawn last frame, by id. Tasks also keep their column's id.
    columns: HashMap<u64, ColumnBox>,
    tasks: HashMap<u64, (u64, TaskBox)>,
    pub ghosts: Vec<Ghost>,
}

impl Anim {
    /// Advances `dt` ms toward `target`, the layout of `board`. Returns what to draw and whether it's still moving.
    /// An infinite `dt` jumps straight to `target`.
    pub fn step(&mut self, board: &Board, target: &Layout, dt: f64) -> (Layout, bool) {
        let slide = 1.0 - (-dt / SLIDE_MS).exp();
        let fade = dt / FADE_MS;
        let mut shown = target.clone();
        let mut columns = HashMap::new();
        let mut tasks = HashMap::new();
        let mut moving = false;
        for (col, board_col) in shown.columns.iter_mut().zip(&board.columns) {
            let to = col.rect;
            if let Some(last) = self.columns.get(&board_col.id) {
                col.rect = ease(last.rect, to, slide);
                col.alpha = last.alpha;
            } else {
                col.alpha = 0.0;
            }
            col.alpha = (col.alpha + fade).min(1.0);
            // The header and "add" button ride along with the column's top and bottom.
            let (dx, dy) = (col.rect.x - to.x, col.rect.y - to.y);
            col.header = Rect { x: col.header.x + dx, y: col.header.y + dy, ..col.header };
            col.add = Rect { x: col.add.x + dx, y: col.add.y + dy + col.rect.h - to.h, ..col.add };
            moving |= col.rect != to || col.alpha < 1.0;

            for (task, board_task) in col.tasks.iter_mut().zip(&board_col.tasks) {
                let to = task.rect;
                match self.tasks.get(&board_task.id) {
                    Some((_, last)) => {
                        task.rect = ease(last.rect, to, slide);
                        task.alpha = (last.alpha + fade).min(1.0);
                    }
                    None => task.alpha = fade.min(1.0),
                }
                moving |= task.rect != to || task.alpha < 1.0;
                tasks.insert(board_task.id, (board_col.id, task.clone()));
            }
            columns.insert(board_col.id, col.clone());
        }

        // A task that vanished with its column fades out as part of that column's ghost.
        for (id, col) in self.columns.drain() {
            if !columns.contains_key(&id) {
                self.ghosts.push(Ghost::Column(col));
            }
        }
        for (id, (col_id, task)) in self.tasks.drain() {
            if !tasks.contains_key(&id) && columns.contains_key(&col_id) {
                self.ghosts.push(Ghost::Task(task));
            }
        }
        self.ghosts.retain_mut(|ghost| {
            let alpha = match ghost {
                Ghost::Column(c) => &mut c.alpha,
                Ghost::Task(t) => &mut t.alpha,
            };
            *alpha -= fade;
            *alpha > 0.0
        });

        self.columns = columns;
        self.tasks = tasks;
        (shown, moving || !self.ghosts.is_empty())
    }

    /// Moves a task (by id) to `at`, so it settles from there. Used when a drag drops it.
    pub fn place_task(&mut self, id: u64, at: (f64, f64)) {
        if let Some((_, task)) = self.tasks.get_mut(&id) {
            task.rect = Rect { x: at.0, y: at.1, ..task.rect };
        }
    }

    /// Moves a column and its tasks so the column's top-left is at `at`.
    pub fn place_column(&mut self, id: u64, at: (f64, f64)) {
        let Some(col) = self.columns.get_mut(&id) else { return };
        let (dx, dy) = (at.0 - col.rect.x, at.1 - col.rect.y);
        col.rect = Rect { x: at.0, y: at.1, ..col.rect };
        for (_, task) in self.tasks.values_mut().filter(|(c, _)| *c == id) {
            task.rect = Rect { x: task.rect.x + dx, y: task.rect.y + dy, ..task.rect };
        }
    }
}

/// Moves `from` a fraction `k` of the way to `to`, snapping when it lands within half a pixel.
fn ease(from: Rect, to: Rect, k: f64) -> Rect {
    let f = |a: f64, b: f64| {
        let v = a + (b - a) * k;
        if (b - v).abs() < 0.5 { b } else { v }
    };
    Rect { x: f(from.x, to.x), y: f(from.y, to.y), w: f(from.w, to.w), h: f(from.h, to.h) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{board, Target};

    fn layout(b: &Board) -> Layout {
        crate::layout::layout(b, None, &|_, text| text.len() as f64 * 7.0)
    }

    #[test]
    fn deleted_task_fades_out_while_the_rest_slide_up() {
        let mut b = board(&[&["a", "b"]]);
        let mut anim = Anim::default();
        anim.step(&b, &layout(&b), f64::INFINITY);
        let b_was = layout(&b).columns[0].tasks[1].rect;

        b.cut(&Target::Tasks(0, 0..1));
        let target = layout(&b);
        let (shown, moving) = anim.step(&b, &target, 16.0);
        assert!(moving);
        assert!(matches!(&anim.ghosts[..], [Ghost::Task(t)] if t.alpha < 1.0));
        let b_now = shown.columns[0].tasks[0].rect;
        assert!(b_now.y < b_was.y && b_now.y > target.columns[0].tasks[0].rect.y);

        let (shown, moving) = anim.step(&b, &target, 1000.0);
        assert!(!moving && anim.ghosts.is_empty());
        assert_eq!(shown.columns[0].tasks[0].rect, target.columns[0].tasks[0].rect);
    }

    #[test]
    fn new_task_fades_in() {
        let mut b = board(&[&["a"]]);
        let mut anim = Anim::default();
        anim.step(&b, &layout(&b), f64::INFINITY);
        b.insert_task(0, 0, "new".into());
        let (shown, _) = anim.step(&b, &layout(&b), 16.0);
        assert!(shown.columns[0].tasks[0].alpha < 1.0);
        assert_eq!(shown.columns[0].tasks[1].alpha, 1.0);
    }

    #[test]
    fn deleting_a_column_ghosts_it_once() {
        let mut b = board(&[&["a", "b"], &["c"]]);
        let mut anim = Anim::default();
        anim.step(&b, &layout(&b), f64::INFINITY);
        b.cut(&Target::Column(0));
        anim.step(&b, &layout(&b), 16.0);
        assert!(matches!(&anim.ghosts[..], [Ghost::Column(_)]));
    }
}
