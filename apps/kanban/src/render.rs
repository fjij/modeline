//! Draws a `Layout` onto a 2D canvas. Knows nothing about input or storage.

use std::cell::Cell;
use std::ops::Range;

use web_sys::CanvasRenderingContext2d as Ctx;

use crate::anim::Ghost;
use crate::layout::{
    delete_rect, ColumnBox, Hit, Layout, Rect, TaskBox, BOLD_FONT, CARD_GAP, CARD_PAD_X, CARD_PAD_Y, FONT, GAP, LINE_H,
};
use crate::model::Item;
use crate::nav;

pub struct Theme {
    pub bg: &'static str,
    pub column: &'static str,
    pub card: &'static str,
    pub text: &'static str,
    pub muted: &'static str,
    pub accent: &'static str,
    pub hover: &'static str,
    /// Fill for the cursor in visual mode.
    pub selection: &'static str,
    /// Fill behind search matches.
    pub search: &'static str,
}

pub const LIGHT: Theme = Theme {
    bg: "#f4f4f5",
    column: "#e4e4e7",
    card: "#ffffff",
    text: "#18181b",
    muted: "#71717a",
    accent: "#3b82f6",
    hover: "#d4d4d8",
    selection: "#dbeafe",
    search: "#fde68a",
};

pub const DARK: Theme = Theme {
    bg: "#0f0f11",
    column: "#1b1b1f",
    card: "#27272a",
    text: "#e4e4e7",
    muted: "#a1a1aa",
    accent: "#60a5fa",
    hover: "#3f3f46",
    selection: "#1e3a5f",
    search: "#854d0e",
};

#[derive(Clone, Copy)]
pub struct Dragged {
    pub item: Item,
    /// Top-left of the dragged task or column, in board coordinates.
    pub at: (f64, f64),
}

pub struct Scene<'a> {
    pub layout: &'a Layout,
    pub theme: &'a Theme,
    pub size: (f64, f64),
    pub dpr: f64,
    pub scroll: (f64, f64),
    pub hover: Option<Hit>,
    pub selected: Option<Item>,
    /// Visual mode's tasks: (column, range).
    pub visual: Option<(usize, Range<usize>)>,
    pub dragged: Option<Dragged>,
    pub drop: Option<Item>,
    /// Deleted items fading out.
    pub ghosts: &'a [Ghost],
    /// Search text to highlight in tasks.
    pub query: Option<&'a str>,
    /// (keys, description) rows, when the help panel is open.
    pub help: Option<&'a [(String, &'static str)]>,
    /// Bottom-left status line: mode, count and keys typed so far.
    pub status: &'a str,
}

impl Scene<'_> {
    fn visible(&self, r: &Rect) -> bool {
        r.x + r.w >= self.scroll.0
            && r.x <= self.scroll.0 + self.size.0
            && r.y + r.h >= self.scroll.1
            && r.y <= self.scroll.1 + self.size.1
    }
}

pub fn draw(ctx: &Ctx, s: &Scene) {
    let t = s.theme;
    let _ = ctx.set_transform(s.dpr, 0.0, 0.0, s.dpr, 0.0, 0.0);
    ctx.set_fill_style_str(t.bg);
    ctx.fill_rect(0.0, 0.0, s.size.0, s.size.1);
    let _ = ctx.translate(-s.scroll.0, -s.scroll.1);

    for ghost in s.ghosts {
        draw_ghost(ctx, t, ghost);
    }
    let dragged_column = match s.dragged {
        Some(Dragged { item: Item::Column(c), .. }) => Some(c),
        _ => None,
    };
    for (c, col) in s.layout.columns.iter().enumerate() {
        if s.visible(&col.rect) {
            draw_column(ctx, s, c, col, if dragged_column == Some(c) { 0.3 } else { 1.0 });
        }
    }

    let add = s.layout.add_column;
    ctx.set_font(FONT);
    fill_rounded(ctx, add, 10.0, if s.hover == Some(Hit::AddColumn) { t.hover } else { t.column });
    label(ctx, "+ Add column", add, t.muted);
    if s.selected == Some(Item::Column(s.layout.columns.len())) {
        stroke_rounded(ctx, add, 10.0, t.accent);
    }

    ctx.set_fill_style_str(t.accent);
    match s.drop {
        Some(Item::Task(c, i)) => {
            let col = &s.layout.columns[c];
            let y = col.tasks.get(i).map_or(col.add.y, |task| task.rect.y) - CARD_GAP / 2.0;
            ctx.fill_rect(col.add.x, y - 1.0, col.add.w, 2.0);
        }
        Some(Item::Column(i)) => {
            let x = s.layout.columns.get(i).map_or(add.x, |col| col.rect.x) - GAP / 2.0;
            ctx.fill_rect(x - 1.0, GAP, 2.0, s.layout.height - 2.0 * GAP);
        }
        None => {}
    }

    match s.dragged {
        Some(Dragged { item: Item::Task(c, i), at }) => {
            let task = &s.layout.columns[c].tasks[i];
            ctx.set_font(FONT);
            set_shadow(ctx, true);
            draw_card(ctx, t, task, Rect { x: at.0, y: at.1, ..task.rect }, false, false, false, s.query);
            set_shadow(ctx, false);
        }
        Some(Dragged { item: Item::Column(c), at }) => {
            let col = &s.layout.columns[c];
            let _ = ctx.translate(at.0 - col.rect.x, at.1 - col.rect.y);
            set_shadow(ctx, true);
            fill_rounded(ctx, col.rect, 10.0, t.column);
            set_shadow(ctx, false);
            draw_column(ctx, s, c, col, 1.0);
        }
        None => {}
    }

    if let Some(rows) = s.help {
        draw_help(ctx, s, rows);
    }
    if !s.status.is_empty() {
        let _ = ctx.set_transform(s.dpr, 0.0, 0.0, s.dpr, 0.0, 0.0);
        ctx.set_font(FONT);
        label(ctx, s.status, Rect { x: 0.0, y: s.size.1 - LINE_H - GAP, w: 0.0, h: LINE_H }, t.muted);
    }
}

fn draw_column(ctx: &Ctx, s: &Scene, c: usize, col: &ColumnBox, alpha: f64) {
    let t = s.theme;
    let alpha = alpha * col.alpha;
    ctx.set_global_alpha(alpha);
    fill_rounded(ctx, col.rect, 10.0, t.column);

    ctx.set_font(BOLD_FONT);
    label(ctx, &col.title, col.header, t.text);
    if s.selected == Some(Item::Column(c)) {
        stroke_rounded(ctx, col.rect, 10.0, t.accent);
    }
    if s.dragged.is_none() && matches!(s.hover, Some(Hit::ColumnHeader(h) | Hit::DeleteColumn(h)) if h == c) {
        draw_x(ctx, delete_rect(col.header), t.muted);
    }

    // In visual mode, one outline goes around the range and the cursor is highlighted instead.
    let visual = s.visual.as_ref().filter(|(vc, _)| *vc == c).map(|(_, r)| r);
    ctx.set_font(FONT);
    for (i, task) in col.tasks.iter().enumerate() {
        if !s.visible(&task.rect) {
            continue;
        }
        let dragged = matches!(s.dragged, Some(Dragged { item: Item::Task(dc, di), .. }) if (dc, di) == (c, i));
        let hovered = s.dragged.is_none()
            && matches!(s.hover, Some(Hit::Task(hc, hi) | Hit::DeleteTask(hc, hi)) if (hc, hi) == (c, i));
        let cursor = s.selected == Some(Item::Task(c, i));
        ctx.set_global_alpha(alpha * task.alpha * if dragged { 0.3 } else { 1.0 });
        draw_card(ctx, t, task, task.rect, hovered, cursor && visual.is_none(), cursor && visual.is_some(), s.query);
    }
    ctx.set_global_alpha(alpha);

    if let Some(r) = visual {
        let (first, last) = (col.tasks[r.start].rect, col.tasks[r.end - 1].rect);
        let pad = CARD_GAP / 2.0;
        let around = Rect { x: first.x - pad, y: first.y - pad, w: first.w + 2.0 * pad, h: last.y + last.h - first.y + 2.0 * pad };
        stroke_rounded(ctx, around, 8.0, t.accent);
    }

    if s.hover == Some(Hit::AddTask(c)) {
        fill_rounded(ctx, col.add, 6.0, t.hover);
    }
    label(ctx, "+ Add task", col.add, t.muted);
    if s.selected == Some(Item::Task(c, col.tasks.len())) {
        stroke_rounded(ctx, col.add, 6.0, t.accent);
    }
    ctx.set_global_alpha(1.0);
}

fn draw_ghost(ctx: &Ctx, t: &Theme, ghost: &Ghost) {
    match ghost {
        Ghost::Task(task) => {
            ctx.set_global_alpha(task.alpha);
            ctx.set_font(FONT);
            draw_card(ctx, t, task, task.rect, false, false, false, None);
        }
        Ghost::Column(col) => {
            ctx.set_global_alpha(col.alpha);
            fill_rounded(ctx, col.rect, 10.0, t.column);
            ctx.set_font(BOLD_FONT);
            label(ctx, &col.title, col.header, t.text);
            ctx.set_font(FONT);
            for task in &col.tasks {
                draw_card(ctx, t, task, task.rect, false, false, false, None);
            }
            label(ctx, "+ Add task", col.add, t.muted);
        }
    }
    ctx.set_global_alpha(1.0);
}

#[allow(clippy::too_many_arguments)]
fn draw_card(
    ctx: &Ctx,
    t: &Theme,
    task: &TaskBox,
    r: Rect,
    hovered: bool,
    selected: bool,
    highlighted: bool,
    query: Option<&str>,
) {
    fill_rounded(ctx, r, 6.0, if highlighted { t.selection } else { t.card });
    for (k, line) in task.lines.iter().enumerate() {
        let (x, top) = (r.x + CARD_PAD_X, r.y + CARD_PAD_Y + LINE_H * k as f64);
        // A match split across a line wrap isn't highlighted.
        ctx.set_fill_style_str(t.search);
        for m in query.map(|q| nav::matches(line, q)).unwrap_or_default() {
            let width = |s: &str| ctx.measure_text(s).map_or(0.0, |m| m.width());
            ctx.fill_rect(x + width(&line[..m.start]), top, width(&line[m]), LINE_H);
        }
        ctx.set_fill_style_str(t.text);
        fill_line(ctx, line, x, top);
    }
    if selected {
        stroke_rounded(ctx, r, 6.0, t.accent);
    }
    if hovered {
        draw_x(ctx, delete_rect(r), t.muted);
    }
}

/// Drawn in screen coordinates, bottom-right. Wraps into more columns when it doesn't fit the height.
fn draw_help(ctx: &Ctx, s: &Scene, rows: &[(String, &str)]) {
    const HELP_COL_W: f64 = 300.0;
    const DESC_X: f64 = 150.0;
    let t = s.theme;
    let _ = ctx.set_transform(s.dpr, 0.0, 0.0, s.dpr, 0.0, 0.0);
    let per_col = (((s.size.1 - 2.0 * GAP - 2.0 * CARD_PAD_Y) / LINE_H).floor() as usize).max(1);
    let cols = rows.len().div_ceil(per_col);
    let h = rows.len().min(per_col) as f64 * LINE_H + 2.0 * CARD_PAD_Y;
    let w = cols as f64 * HELP_COL_W;
    let r = Rect { x: s.size.0 - w - GAP, y: s.size.1 - h - GAP, w, h };
    set_shadow(ctx, true);
    fill_rounded(ctx, r, 10.0, t.card);
    set_shadow(ctx, false);
    ctx.set_font(FONT);
    for (k, (keys, what)) in rows.iter().enumerate() {
        let x = r.x + (k / per_col) as f64 * HELP_COL_W + CARD_PAD_X;
        let y = r.y + CARD_PAD_Y + LINE_H * (k % per_col) as f64;
        ctx.set_fill_style_str(t.text);
        fill_line(ctx, keys, x, y);
        ctx.set_fill_style_str(t.muted);
        fill_line(ctx, what, x + DESC_X, y);
    }
}

fn label(ctx: &Ctx, text: &str, r: Rect, color: &str) {
    ctx.set_fill_style_str(color);
    fill_line(ctx, text, r.x + CARD_PAD_X, r.y + (r.h - LINE_H) / 2.0);
}

thread_local! {
    static BASELINE: Cell<f64> = const { Cell::new(LINE_H * 0.75) };
}

/// Sets how far below a line's top the browser draws its text baseline, in a `LINE_H`-tall line.
/// Measured from the DOM, since browsers round font metrics differently per OS. With it,
/// canvas text lands exactly where the editor shows it.
pub fn set_baseline(baseline: f64) {
    BASELINE.with(|b| b.set(baseline));
}

/// Draws one line of text in a `LINE_H`-tall line whose top is at `top`.
fn fill_line(ctx: &Ctx, text: &str, x: f64, top: f64) {
    let _ = ctx.fill_text(text, x, top + BASELINE.with(Cell::get));
}

fn draw_x(ctx: &Ctx, r: Rect, color: &str) {
    let p = 6.0;
    ctx.set_stroke_style_str(color);
    ctx.set_line_width(1.5);
    ctx.begin_path();
    ctx.move_to(r.x + p, r.y + p);
    ctx.line_to(r.x + r.w - p, r.y + r.h - p);
    ctx.move_to(r.x + r.w - p, r.y + p);
    ctx.line_to(r.x + p, r.y + r.h - p);
    ctx.stroke();
}

fn set_shadow(ctx: &Ctx, on: bool) {
    if on {
        ctx.set_shadow_color("rgba(0, 0, 0, 0.25)");
        ctx.set_shadow_blur(12.0);
        ctx.set_shadow_offset_y(4.0);
    } else {
        ctx.set_shadow_color("transparent");
    }
}

fn fill_rounded(ctx: &Ctx, r: Rect, radius: f64, color: &str) {
    path_rounded(ctx, r, radius);
    ctx.set_fill_style_str(color);
    ctx.fill();
}

fn stroke_rounded(ctx: &Ctx, r: Rect, radius: f64, color: &str) {
    path_rounded(ctx, Rect { x: r.x + 1.0, y: r.y + 1.0, w: r.w - 2.0, h: r.h - 2.0 }, radius);
    ctx.set_stroke_style_str(color);
    ctx.set_line_width(2.0);
    ctx.stroke();
}

fn path_rounded(ctx: &Ctx, r: Rect, radius: f64) {
    ctx.begin_path();
    ctx.move_to(r.x + radius, r.y);
    let _ = ctx.arc_to(r.x + r.w, r.y, r.x + r.w, r.y + r.h, radius);
    let _ = ctx.arc_to(r.x + r.w, r.y + r.h, r.x, r.y + r.h, radius);
    let _ = ctx.arc_to(r.x, r.y + r.h, r.x, r.y, radius);
    let _ = ctx.arc_to(r.x, r.y, r.x + r.w, r.y, radius);
    ctx.close_path();
}
