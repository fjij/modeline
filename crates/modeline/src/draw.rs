//! What the apps draw with on a 2D canvas: the theme, fonts, text and shapes, a line of markdown, the write
//! plan, and the bars that stand in for what's loading.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use web_sys::{CanvasRenderingContext2d as Ctx, HtmlImageElement};

use crate::markdown::{self, Style};
use crate::plan::OpState;
use crate::rows::{matches, Rows, BOX_PAD, LINE_H};
use crate::syntax::Token;

pub const UI: &str = "13px system-ui, -apple-system, sans-serif";

pub const UI_BOLD: &str = "600 13px system-ui, -apple-system, sans-serif";

pub const MONO: &str = "12px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace";

/// A page's title: the PR's, or "Inbox".
pub const TITLE: &str = "600 20px system-ui, -apple-system, sans-serif";

/// An inbox section's heading.
pub const HEADING: &str = "600 16px system-ui, -apple-system, sans-serif";

/// A group's heading inside a section.
pub const SUBHEADING: &str = "600 12px system-ui, -apple-system, sans-serif";

/// The words in a status pill in the inbox.
pub const STATUS: &str = "600 11px system-ui, -apple-system, sans-serif";

/// A file's path, over its diff.
pub const FILE: &str = "600 13px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace";

pub const MONO_BOLD: &str = "600 12px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace";

pub const UI_FAMILY: &str = "system-ui, -apple-system, sans-serif";

pub const MONO_FAMILY: &str = "ui-monospace, SFMono-Regular, Menlo, Consolas, monospace";

thread_local! {
    /// The font lists to draw prose and code in, when a config names fonts to try first.
    static FAMILIES: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
}

/// Names the fonts to try before the usual ones, for prose and for code: empty for neither. Returns the two
/// lists, for the page's own text.
pub fn set_families(ui: &str, mono: &str) -> (String, String) {
    let list = |first: &str, usual: &str| if first.is_empty() { usual.to_string() } else { format!("{first}, {usual}") };
    let lists = (list(ui, UI_FAMILY), list(mono, MONO_FAMILY));
    FAMILIES.set((!ui.is_empty() || !mono.is_empty()).then(|| lists.clone()));
    lists
}

/// `font`, one of the ones here, in the config's fonts.
pub fn css(font: &str) -> String {
    FAMILIES.with_borrow(|families| match families {
        Some((ui, mono)) => font.replace(UI_FAMILY, ui).replace(MONO_FAMILY, mono),
        None => font.to_string(),
    })
}

/// Draws text in `font` from here on.
pub fn set_font(ctx: &Ctx, font: &str) {
    ctx.set_font(&css(font));
}

pub const PAD: f64 = 16.0;

/// A wash over what a click would act on, under the mouse. It shows on light and dark alike.
pub const HOVER: &str = "rgba(128, 128, 128, 0.16)";

pub use crate::theme::{Theme, DARK, LIGHT};

/// The font for markdown text: prose in the UI's sans-serif, code in monospace, both scaled up for headings.
pub fn font(style: Style, scale: f64) -> String {
    let (weight, size, family) = match style {
        Style::Code | Style::Syntax(_) => ("", 12.0, "ui-monospace, SFMono-Regular, Menlo, Consolas, monospace"),
        Style::Bold => ("600 ", 13.0, "system-ui, -apple-system, sans-serif"),
        Style::Italic => ("italic ", 13.0, "system-ui, -apple-system, sans-serif"),
        _ => ("", 13.0, "system-ui, -apple-system, sans-serif"),
    };
    format!("{weight}{:.1}px {family}", size * scale)
}

/// Measures characters for markdown layout on a canvas of its own, remembering each answer.
pub struct Measurer {
    ctx: Ctx,
    widths: RefCell<HashMap<(Style, u64, char), f64>>,
}

impl Measurer {
    pub fn new(ctx: Ctx) -> Measurer {
        Measurer { ctx, widths: RefCell::new(HashMap::new()) }
    }

    /// Forgets what it measured, for when the fonts change.
    pub fn clear(&self) {
        self.widths.borrow_mut().clear();
    }

    pub fn measure(&self, style: Style, scale: f64, c: char) -> f64 {
        *self.widths.borrow_mut().entry((style, scale.to_bits(), c)).or_insert_with(|| {
            set_font(&self.ctx, &font(style, scale));
            self.ctx.measure_text(&c.to_string()).map_or(7.0, |m| m.width())
        })
    }
}

#[derive(Clone, Copy)]
pub struct Frame<'a> {
    pub theme: &'a Theme,
    pub size: (f64, f64),
    pub dpr: f64,
    pub char_w: f64,
    /// Search text to highlight.
    pub query: Option<&'a str>,
    /// How far from the canvas's left edge this is drawn, beside the file tree.
    pub left: f64,
}

/// How far from a heading's left edge a click still lands on its fold arrow.
pub const ARROW_W: f64 = PAD + 16.0;

/// Draws a heading's fold arrow, lit up when the mouse is over it: one click there folds.
pub fn draw_arrow(ctx: &Ctx, f: &Frame, folded: bool, hover: bool, x: f64, mid: f64) {
    let t = f.theme;
    if hover {
        // See-through, so it darkens whatever is behind it: the page, or a selected row's blue.
        rounded(ctx, (x - 6.0, mid - 10.0, 20.0, 20.0), 5.0, Some("rgba(128, 128, 128, 0.22)"), None);
    }
    ctx.set_fill_style_str(if hover { t.text } else { t.muted });
    text(ctx, if folded { "▸" } else { "▾" }, x, mid);
}

/// A round profile picture `size` across, centred on `mid`, or a grey circle until it loads.
pub fn draw_avatar(ctx: &Ctx, f: &Frame, img: Option<&HtmlImageElement>, x: f64, mid: f64, size: f64) {
    let r = size / 2.0;
    ctx.save();
    ctx.begin_path();
    let _ = ctx.arc(x + r, mid, r, 0.0, std::f64::consts::TAU);
    ctx.clip();
    fill(ctx, x, mid - r, size, size, f.theme.border);
    if let Some(img) = img.filter(|i| i.complete() && i.natural_width() > 0) {
        let _ = ctx.draw_image_with_html_image_element_and_dw_and_dh(img, x, mid - r, size, size);
    }
    ctx.restore();
    // A faint ring in the text's colour, just outside the edge, so a picture close to the background's colour
    // still stands out from it.
    ctx.save();
    ctx.set_global_alpha(0.2);
    ctx.set_stroke_style_str(f.theme.text);
    ctx.set_line_width(1.0);
    ctx.begin_path();
    let _ = ctx.arc(x + r, mid, r + 0.5, 0.0, std::f64::consts::TAU);
    ctx.stroke();
    ctx.restore();
}

/// A comment's image, as big as fits in its box without changing shape, or an empty box until it loads.
pub fn draw_image(ctx: &Ctx, f: &Frame, img: Option<&HtmlImageElement>, x: f64, y: f64, image: &markdown::Image) {
    match img.and_then(|img| Some((img, natural(img)?))) {
        Some((img, size)) => {
            let (w, h) = contain(size, (image.w, image.h));
            let _ = ctx.draw_image_with_html_image_element_and_dw_and_dh(img, x, y, w, h);
        }
        None => rounded(ctx, (x, y, image.w, image.h), 4.0, None, Some(f.theme.border)),
    }
}

/// A loaded image's size.
pub fn natural(img: &HtmlImageElement) -> Option<(f64, f64)> {
    (img.complete() && img.natural_width() > 0).then(|| (img.natural_width() as f64, img.natural_height() as f64))
}

/// As big as `size` gets inside `room` without changing shape.
pub fn contain(size: (f64, f64), room: (f64, f64)) -> (f64, f64) {
    // Never bigger than it is.
    let k = (room.0 / size.0).min(room.1 / size.1).min(1.0);
    (size.0 * k, size.1 * k)
}

pub fn token_color(t: &Theme, token: Token) -> &'static str {
    match token {
        Token::Plain => t.text,
        Token::Keyword => t.syntax[0],
        Token::String => t.syntax[1],
        Token::Comment => t.syntax[2],
        Token::Number => t.syntax[3],
        Token::Type => t.syntax[4],
        Token::Function => t.syntax[5],
    }
}

/// A piece of a diff line in monospace, each run of one token in its colour. Missing tokens are plain.
pub fn draw_code(ctx: &Ctx, f: &Frame, text: &str, tokens: &[Token], x: f64, top: f64) {
    let chars: Vec<char> = text.chars().collect();
    let mut start = 0;
    while start < chars.len() {
        let token = tokens.get(start).copied().unwrap_or_default();
        let end = (start..chars.len()).find(|&i| tokens.get(i).copied().unwrap_or_default() != token).unwrap_or(chars.len());
        ctx.set_fill_style_str(token_color(f.theme, token));
        mono_line(ctx, &chars[start..end].iter().collect::<String>(), x + start as f64 * f.char_w, top);
        start = end;
    }
}

/// One line of rendered markdown, its spans at their places from `x`, with any table borders or rule.
pub fn draw_line(ctx: &Ctx, f: &Frame, line: &markdown::Line, x: f64, top: f64) {
    let t = f.theme;
    let (h, text_top) = (line.height(), top + line.pad.0);
    // Layout adds up single characters, but text drawn whole sits a little tighter, so a span that follows
    // another directly starts where that one really ended.
    let mut drawn: Option<(f64, f64)> = None;
    for span in &line.spans {
        set_font(ctx, &font(span.style, line.scale));
        let sx = match drawn {
            Some((laid_end, real_end)) if (laid_end - span.x).abs() < 0.01 => real_end,
            _ => x + span.x,
        };
        drawn = Some((span.x + span.w, sx + width(ctx, &span.text)));
        let color = match span.style {
            Style::Syntax(token) => token_color(t, token),
            Style::Link => t.accent,
            Style::Muted => t.muted,
            _ => t.text,
        };
        if matches!(span.style, Style::Code | Style::Syntax(_)) {
            fill(ctx, sx - 1.0, text_top + 1.0, width(ctx, &span.text) + 2.0, LINE_H * line.scale - 2.0, t.border);
        }
        mark_matches(ctx, f, &span.text, sx, text_top, LINE_H * line.scale);
        ctx.set_fill_style_str(color);
        // Bigger text sits lower, keeping its baseline the same distance from the line's bottom.
        mono_line(ctx, &span.text, sx, text_top + LINE_H * (line.scale - 1.0));
    }
    // Half-pixel positions keep one-pixel lines sharp.
    let sharp = |v: f64| v.floor() + 0.5;
    ctx.set_stroke_style_str(t.border);
    ctx.set_line_width(1.0);
    ctx.begin_path();
    if let Some(edges) = &line.edges {
        let (left, right) = (x + edges.xs[0], x + edges.xs[edges.xs.len() - 1]);
        for &ex in &edges.xs {
            ctx.move_to(sharp(x + ex), top);
            ctx.line_to(sharp(x + ex), top + h);
        }
        for (on, y) in [(edges.top, top), (edges.bottom, top + h - 1.0)] {
            if on {
                ctx.move_to(left, sharp(y));
                ctx.line_to(right, sharp(y));
            }
        }
    }
    if line.rule {
        ctx.move_to(x, sharp(top + h / 2.0));
        ctx.line_to(f.size.0 - PAD - BOX_PAD, sharp(top + h / 2.0));
    }
    ctx.stroke();
}

pub struct Overlay<'a> {
    /// The `:w` plan: one line per API call, and the one the cursor is on.
    pub plan: Option<(&'a [(String, OpState)], usize)>,
    /// Bottom-left: mode, count and keys typed so far, then any message.
    pub status: &'a str,
    /// A full-screen hint when there's nothing else to show.
    pub empty: Option<&'a str>,
}

/// Draws what sits over a screen. `site` is where the plan writes to, like "GitHub".
pub fn draw_overlay(ctx: &Ctx, f: &Frame, o: &Overlay, site: &str) {
    let t = f.theme;
    if let Some(empty) = o.empty {
        set_font(ctx, UI);
        ctx.set_fill_style_str(t.muted);
        for (k, line) in empty.lines().enumerate() {
            let w = width(ctx, line);
            text(ctx, line, (f.size.0 - w) / 2.0, f.size.1 / 2.0 - 20.0 + k as f64 * 22.0);
        }
    }
    if let Some((plan, cursor)) = o.plan {
        draw_plan(ctx, f, plan, cursor, site);
    }
    if !o.status.is_empty() {
        set_font(ctx, UI);
        let w = width(ctx, o.status) + 2.0 * 10.0;
        let r = (PAD - 8.0, f.size.1 - 36.0, w, 26.0);
        rounded(ctx, r, 6.0, Some(t.surface), Some(t.border));
        ctx.set_fill_style_str(t.text);
        text(ctx, o.status, PAD + 2.0, f.size.1 - 23.0);
    }
}

/// Where the plan's box sits on a screen of `size`, for a plan of `ops` calls.
pub fn plan_rect(size: (f64, f64), ops: usize) -> (f64, f64, f64, f64) {
    let w = (size.0 - 2.0 * PAD).min(760.0);
    let h = ((ops as f64 + 3.0) * 24.0 + 24.0).min(size.1 - 2.0 * PAD);
    ((size.0 - w) / 2.0, (size.1 - h) / 2.0, w, h)
}

pub const PLAN_ROW_H: f64 = 24.0;

/// The plan's calls that show on a screen of `size`, with the cursor's among them: the first, and how many.
pub fn plan_window(size: (f64, f64), ops: usize, cursor: usize) -> (usize, usize) {
    let (.., h) = plan_rect(size, ops);
    let fits = (((h - 3.0 * PLAN_ROW_H - 24.0) / PLAN_ROW_H).floor().max(1.0) as usize).min(ops);
    ((cursor + 1).saturating_sub(fits), fits)
}

/// Which of the plan's calls is at (`x`, `y`).
pub fn plan_hit(size: (f64, f64), ops: usize, cursor: usize, (x, y): (f64, f64)) -> Option<usize> {
    let (left, top, w, _) = plan_rect(size, ops);
    let (first, fits) = plan_window(size, ops, cursor);
    let k = ((y - top - 12.0) / PLAN_ROW_H - 1.0).floor();
    (x >= left && x < left + w && k >= 0.0 && (k as usize) < fits).then(|| first + k as usize)
}

pub fn draw_plan(ctx: &Ctx, f: &Frame, plan: &[(String, OpState)], cursor: usize, site: &str) {
    let t = f.theme;
    let row_h = PLAN_ROW_H;
    let (x, y, w, h) = plan_rect(f.size, plan.len());
    set_shadow(ctx, true);
    rounded(ctx, (x, y, w, h), 10.0, Some(t.bg), Some(t.border));
    set_shadow(ctx, false);
    let finished = plan.iter().all(|(_, s)| matches!(s, OpState::Done | OpState::Failed(_)));
    let started = plan.iter().any(|(_, s)| *s != OpState::Waiting);
    let title = match (started, finished) {
        (false, _) => format!("Write {} to {site}?", if plan.len() == 1 { "1 change".to_string() } else { format!("{} changes", plan.len()) }),
        (true, false) => "Writing…".to_string(),
        (true, true) => "Some changes failed. They stay in your edits.".to_string(),
    };
    set_font(ctx, UI_BOLD);
    ctx.set_fill_style_str(t.text);
    text(ctx, &title, x + PAD, y + 12.0 + row_h / 2.0);
    set_font(ctx, UI);
    let (first, fits) = plan_window(f.size, plan.len(), cursor);
    for (k, (label, state)) in plan.iter().skip(first).take(fits).enumerate() {
        let mid = y + 12.0 + (k as f64 + 1.5) * row_h;
        if first + k == cursor {
            band(ctx, x + 1.0, mid - row_h / 2.0, w - 2.0, row_h, t.cursor);
        }
        let (mark, color) = match state {
            OpState::Waiting => ("·", t.muted),
            OpState::Running => ("…", t.wait),
            OpState::Done => ("✓", t.good),
            OpState::Failed(_) => ("✗", t.bad),
        };
        ctx.set_fill_style_str(color);
        text(ctx, mark, x + PAD, mid);
        let mut line = label.clone();
        if let OpState::Failed(why) = state {
            line += &format!(" — {why}");
        }
        ctx.set_fill_style_str(if matches!(state, OpState::Failed(_)) { t.bad } else { t.text });
        // The cursor's line is live: one too long for the plan goes round, to be read whole.
        set_live((first + k == cursor).then(|| plan_cursor_since(cursor)));
        text_in(ctx, f, &line, x + PAD + 20.0, mid, w - 2.0 * PAD - 20.0);
        set_live(None);
    }
}

thread_local! {
    /// The plan's line the cursor was last drawn on, and when it came there.
    static PLAN_CURSOR: Cell<(usize, f64)> = const { Cell::new((usize::MAX, 0.0)) };
}

/// How long the plan's cursor has been on line `cursor`, in milliseconds.
fn plan_cursor_since(cursor: usize) -> f64 {
    let now = js_sys::Date::now();
    let (was, since) = PLAN_CURSOR.with(Cell::get);
    if was != cursor {
        PLAN_CURSOR.with(|at| at.set((cursor, now)));
        return 0.0;
    }
    now - since
}

/// Rows that overlap the screen.
pub fn visible<R>(rows: &Rows<R>, scroll: f64, height: f64) -> impl Iterator<Item = usize> + '_ {
    let first = if rows.rows.is_empty() { 0 } else { rows.first_below(scroll) };
    (first..rows.rows.len()).take_while(move |&i| rows.tops[i] < scroll + height)
}

/// How long ago an ISO time was: "5m", "3h", "2d".
pub fn age(iso: &str) -> String {
    let minutes = ((js_sys::Date::now() - js_sys::Date::parse(iso)) / 60_000.0).max(0.0) as u64;
    match minutes {
        m if m < 60 => format!("{m}m"),
        m if m < 60 * 24 => format!("{}h", m / 60),
        m => format!("{}d", m / 60 / 24),
    }
}

pub fn blank(ctx: &Ctx, f: &Frame) {
    clear(ctx, f);
}

/// Fills `bars` (x, y, width, height) grey, with a light sweeping across them: where text will be once
/// it has loaded. `now` is the time in milliseconds.
pub fn shimmer(ctx: &Ctx, f: &Frame, now: f64, bars: &[(f64, f64, f64, f64)]) {
    let t = f.theme;
    let (every, wide) = (1400.0, 280.0);
    let at = (now % every) / every * (f.size.0 + 2.0 * wide) - wide;
    let light = ctx.create_linear_gradient(at - wide, 0.0, at + wide, 0.0);
    for (stop, color) in [(0.0, t.border), (0.5, t.surface), (1.0, t.border)] {
        let _ = light.add_color_stop(stop, color);
    }
    ctx.set_fill_style_canvas_gradient(&light);
    for &bar in bars {
        rounded(ctx, bar, 4.0, None, None);
        ctx.fill();
    }
}

pub fn clear(ctx: &Ctx, f: &Frame) {
    let _ = ctx.set_transform(f.dpr, 0.0, 0.0, f.dpr, f.dpr * f.left, 0.0);
    fill(ctx, 0.0, 0.0, f.size.0, f.size.1, f.theme.bg);
}

pub fn fill(ctx: &Ctx, x: f64, y: f64, w: f64, h: f64, color: &str) {
    ctx.set_fill_style_str(color);
    ctx.fill_rect(x, y, w, h);
}

/// Fills a row's background, reaching a hair into the row below. Rows that meet between screen pixels would
/// otherwise show a thin line of the page between them.
pub fn band(ctx: &Ctx, x: f64, y: f64, w: f64, h: f64, color: &str) {
    fill(ctx, x, y, w, h + 0.5, color);
}

/// Scrolls what's drawn next by `scroll`, to the nearest screen pixel, so rows land on whole pixels.
pub fn scroll_by(ctx: &Ctx, f: &Frame, scroll: f64) {
    let _ = ctx.translate(0.0, -(scroll * f.dpr).round() / f.dpr);
}

pub fn rounded(ctx: &Ctx, (x, y, w, h): (f64, f64, f64, f64), radius: f64, fill: Option<&str>, stroke: Option<&str>) {
    let (x, y, w, h) = (x + 0.5, y + 0.5, w - 1.0, h - 1.0);
    ctx.begin_path();
    ctx.move_to(x + radius, y);
    let _ = ctx.arc_to(x + w, y, x + w, y + h, radius);
    let _ = ctx.arc_to(x + w, y + h, x, y + h, radius);
    let _ = ctx.arc_to(x, y + h, x, y, radius);
    let _ = ctx.arc_to(x, y, x + w, y, radius);
    ctx.close_path();
    if let Some(color) = fill {
        ctx.set_fill_style_str(color);
        ctx.fill();
    }
    if let Some(color) = stroke {
        ctx.set_stroke_style_str(color);
        ctx.set_line_width(1.0);
        ctx.stroke();
    }
}

pub fn set_shadow(ctx: &Ctx, on: bool) {
    ctx.set_shadow_color(if on { "rgba(0, 0, 0, 0.25)" } else { "transparent" });
    ctx.set_shadow_blur(if on { 24.0 } else { 0.0 });
    ctx.set_shadow_offset_y(if on { 6.0 } else { 0.0 });
}

pub fn width(ctx: &Ctx, s: &str) -> f64 {
    ctx.measure_text(s).map_or(0.0, |m| m.width())
}

/// `s`, cut short with "…" to fit in `max` pixels.
pub fn fit(ctx: &Ctx, s: &str, max: f64) -> String {
    if width(ctx, s) <= max {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate: String = chars[..mid].iter().collect::<String>() + "…";
        if width(ctx, &candidate) <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        return String::new();
    }
    chars[..lo].iter().collect::<String>() + "…"
}

/// UI text, vertically centred on `mid`.
/// Fills behind each match of the search in `s`, drawn from `x` in the current font.
/// A match split across spans or wraps isn't highlighted.
pub fn mark_matches(ctx: &Ctx, f: &Frame, s: &str, x: f64, top: f64, h: f64) {
    for m in f.query.map(|q| matches(s, q)).unwrap_or_default() {
        fill(ctx, x + width(ctx, &s[..m.start]), top, width(ctx, &s[m]), h, f.theme.search);
    }
}

/// Draws `s` in `color` with its search matches lit up behind it: left-aligned at `x`, or ending there.
pub fn found(ctx: &Ctx, f: &Frame, s: &str, x: f64, mid: f64, color: &str, right: bool) {
    let x = if right { x - width(ctx, s) } else { x };
    mark_matches(ctx, f, s, x, mid - LINE_H / 2.0, LINE_H);
    ctx.set_fill_style_str(color);
    text(ctx, s, x, mid);
}

/// The gap between the end of text that loops round its room and its start coming round again.
pub const LOOP_GAP: f64 = 48.0;

thread_local! {
    /// How long the row being drawn has been live, in milliseconds, if it is.
    static LIVE: Cell<Option<f64>> = const { Cell::new(None) };
    /// Whether any text has gone round its room since that was last asked.
    static LOOPED: Cell<bool> = const { Cell::new(false) };
}

/// Says whether what's drawn next is on a live row, the cursor's or the one under the mouse, and for how
/// many milliseconds it has been. Text too long for its room goes round on a live row. Say None once the
/// row is drawn.
pub fn set_live(since: Option<f64>) {
    LIVE.with(|live| live.set(since));
}

/// Whether any text has gone round, or is waiting to, since this was last asked: while it is, the page
/// has to keep drawing.
pub fn take_looped() -> bool {
    LOOPED.with(|looped| looped.replace(false))
}

/// The rows that are live, each with when it became so. A row is whatever an app says one is: a row of a
/// list, a card, a tab.
#[derive(Clone, Debug, PartialEq)]
pub struct Live<K> {
    rows: Vec<(K, f64)>,
}

impl<K> Default for Live<K> {
    fn default() -> Self {
        Live { rows: Vec::new() }
    }
}

impl<K: PartialEq + Clone> Live<K> {
    /// Says which rows are live at `now`. One that was live already stays so from when it became it.
    pub fn keep(&mut self, rows: &[K], now: f64) {
        self.rows.retain(|(row, _)| rows.contains(row));
        for row in rows {
            if !self.rows.iter().any(|(live, _)| live == row) {
                self.rows.push((row.clone(), now));
            }
        }
    }

    /// The live rows that `pick` picks, as it names them, each with how long it has been live at `now`.
    pub fn since<T>(&self, now: f64, pick: impl Fn(&K) -> Option<T>) -> Vec<(T, f64)> {
        self.rows.iter().filter_map(|(row, from)| Some((pick(row)?, now - from))).collect()
    }
}

/// How long `row` has been live, if it's among the live ones.
pub fn live_of<T: PartialEq>(live: &[(T, f64)], row: &T) -> Option<f64> {
    live.iter().find(|(live, _)| live == row).map(|(_, since)| *since)
}

/// How far round text `wide` pixels wide has gone, `since` milliseconds after the cursor or the mouse came
/// to its row: it waits, then goes round until its start is back where it began, and so on, like an old
/// iPod's titles. `gap` is the space between its end and its start coming round. None when it fits in `room`.
pub fn round(wide: f64, room: f64, gap: f64, since: f64) -> Option<f64> {
    // In pixels a millisecond, and how long it waits each time round.
    let (speed, wait) = (0.04, 1200.0);
    let lap = wait + (wide + gap) / speed;
    (wide > room).then(|| ((since.max(0.0) % lap) - wait).max(0.0) * speed)
}

/// How text shows in its room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cut {
    /// It fits.
    Whole,
    /// It goes round, and has gone this far.
    Round(f64),
    /// It's moved this far along, to show a search match the cut would hide.
    Along(f64),
    /// It's cut short with "…".
    Short,
}

/// How text `wide` pixels wide shows in a `room`: whole if it fits; going round if its row has been `live`
/// for some time; else moved along if one of its search matches, which end at `ends`, would be hidden by
/// the cut and its `dots`; else cut short.
pub fn cut(wide: f64, room: f64, live: Option<f64>, ends: &[f64], dots: f64) -> Cut {
    if wide <= room {
        return Cut::Whole;
    }
    if let Some(by) = live.and_then(|since| round(wide, room, LOOP_GAP, since)) {
        return Cut::Round(by);
    }
    match ends.iter().find(|&&end| end > room - dots) {
        Some(end) => Cut::Along((end - room + 8.0).min(wide - room)),
        None => Cut::Short,
    }
}

/// Draws `s` in a space `room` wide that starts at `x`, or with `right`, ends there. `draw` draws a text
/// from a place across the page, in the font and at the height the caller has in mind. Too long for the
/// room, the text is cut short with "…", unless it's moved, clipped to the room: going round on a live row,
/// its start following its end after a gap, or else as far as shows a search match the cut would hide.
/// Returns how wide it is as it shows cut short or whole, which is the same however it's drawn.
#[allow(clippy::too_many_arguments)]
pub fn draw_in(ctx: &Ctx, f: &Frame, s: &str, x: f64, mid: f64, room: f64, right: bool, draw: &dyn Fn(&str, f64)) -> f64 {
    let wide = width(ctx, s);
    if wide <= room {
        draw(s, if right { x - wide } else { x });
        return wide;
    }
    let ends: Vec<f64> = f.query.map(|q| matches(s, q)).unwrap_or_default().into_iter().map(|m| width(ctx, &s[..m.end])).collect();
    let short = fit(ctx, s, room);
    let short_w = width(ctx, &short);
    // Text that ends at a place keeps its start where the cut text's is, so nothing shifts when it moves.
    let (left, room) = if right { (x - short_w, short_w) } else { (x, room) };
    let how = cut(wide, room, LIVE.with(Cell::get), &ends, width(ctx, "…"));
    let (Cut::Round(by) | Cut::Along(by)) = how else {
        draw(&short, left);
        return short_w;
    };
    let round = matches!(how, Cut::Round(_));
    if round {
        LOOPED.with(|looped| looped.set(true));
    }
    // The text is drawn once for each strip of its room, clipped to the strip and as faint as the strip is:
    // it fades out at an edge that cuts it off, over whatever is behind it.
    let alpha = ctx.global_alpha();
    for (from, w, shows) in strips(room, by > 0.5, round || wide - by > room + 0.5) {
        ctx.save();
        ctx.begin_path();
        ctx.rect(left + from, mid - 24.0, w, 48.0);
        ctx.clip();
        ctx.set_global_alpha(alpha * shows);
        draw(s, left - by);
        if round {
            draw(s, left - by + wide + LOOP_GAP);
        }
        ctx.restore();
    }
    short_w
}

/// How far in from an edge of its room text that's cut off there fades out, and in how many steps.
const FADE: f64 = 12.0;
const FADE_STEPS: usize = 4;

/// The strips a `room` is drawn in when text is cut off at its left edge, its right, or both: where each
/// starts across the room, how wide it is, and how much of the text shows in it, from 0 to 1. The middle
/// shows it all, and thin strips step down to an edge that cuts text off. An edge that cuts nothing is crisp.
pub fn strips(room: f64, left: bool, right: bool) -> Vec<(f64, f64, f64)> {
    // A small room keeps a middle.
    let fade = FADE.min(room / 3.0);
    let step = fade / FADE_STEPS as f64;
    let (at_left, at_right) = (if left { fade } else { 0.0 }, if right { fade } else { 0.0 });
    let faint = |k: usize| (k as f64 + 0.5) / FADE_STEPS as f64;
    let steps = |edge: bool| (0..FADE_STEPS).filter(move |_| edge);
    let lefts = steps(left).map(|k| (k as f64 * step, step, faint(k)));
    let rights = steps(right).map(|k| (room - (k + 1) as f64 * step, step, faint(k)));
    std::iter::once((at_left, room - at_left - at_right, 1.0)).chain(lefts).chain(rights).collect()
}

/// Draws `s` like `found`, in a space `room` wide: see `draw_in`.
#[allow(clippy::too_many_arguments)]
pub fn found_in(ctx: &Ctx, f: &Frame, s: &str, x: f64, mid: f64, room: f64, color: &str, right: bool) -> f64 {
    draw_in(ctx, f, s, x, mid, room, right, &|s, x| found(ctx, f, s, x, mid, color, false))
}

/// Draws `s` like `text`, in the colour that's set, in a space `room` wide: see `draw_in`.
pub fn text_in(ctx: &Ctx, f: &Frame, s: &str, x: f64, mid: f64, room: f64) -> f64 {
    draw_in(ctx, f, s, x, mid, room, false, &|s, x| text(ctx, s, x, mid))
}

/// Like `found`, for a line of code or other monospace text with its top at `top`.
pub fn found_mono(ctx: &Ctx, f: &Frame, s: &str, x: f64, top: f64, color: &str) {
    mark_matches(ctx, f, s, x, top, LINE_H);
    ctx.set_fill_style_str(color);
    mono_line(ctx, s, x, top);
}

pub fn text(ctx: &Ctx, s: &str, x: f64, mid: f64) {
    ctx.set_text_baseline("middle");
    let _ = ctx.fill_text(s, x, mid);
}

pub fn right_text(ctx: &Ctx, s: &str, right: f64, mid: f64) {
    text(ctx, s, right - width(ctx, s), mid);
}

thread_local! {
    static BASELINE: Cell<f64> = const { Cell::new(LINE_H * 0.75) };
}

/// Sets how far below a line's top the browser draws the monospace baseline, in a `LINE_H`-tall line.
/// Measured from the DOM, so canvas text lands exactly where the comment editor shows it.
pub fn set_baseline(baseline: f64) {
    BASELINE.with(|b| b.set(baseline));
}

/// One line of monospace text in a `LINE_H`-tall line whose top is at `top`.
pub fn mono_line(ctx: &Ctx, s: &str, x: f64, top: f64) {
    ctx.set_text_baseline("alphabetic");
    let _ = ctx.fill_text(s, x, top + BASELINE.with(Cell::get));
}

pub fn right_mono(ctx: &Ctx, s: &str, right: f64, top: f64) {
    mono_line(ctx, s, right - width(ctx, s), top);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_goes_round_and_round() {
        // 152 pixels round at 0.04 a millisecond is 3800ms, after a wait of 1200.
        let at = |since| round(104.0, 100.0, 48.0, since);
        assert_eq!([at(0.0), at(1199.0), at(2200.0), at(4999.0).map(f64::round)], [Some(0.0), Some(0.0), Some(40.0), Some(152.0)]);
        assert_eq!([at(5000.0), at(7200.0)], [Some(0.0), Some(40.0)], "then it waits and goes round again");
        assert_eq!(round(100.0, 100.0, 48.0, 5000.0), None, "a name that fits stays put");
    }

    #[test]
    fn text_too_long_for_its_room_goes_round_on_a_live_row_or_shows_its_match() {
        assert_eq!(cut(90.0, 100.0, Some(5000.0), &[80.0], 10.0), Cut::Whole, "text that fits is left alone, live or not");
        assert_eq!(cut(200.0, 100.0, Some(0.0), &[], 10.0), Cut::Round(0.0), "on a live row it waits to go round");
        assert_eq!(cut(200.0, 100.0, Some(1700.0), &[150.0], 10.0), Cut::Round(20.0), "and goes round, whatever it matches");
        assert_eq!(cut(200.0, 100.0, None, &[50.0, 150.0], 10.0), Cut::Along(58.0), "else a match the cut hides comes into view");
        assert_eq!(cut(200.0, 100.0, None, &[195.0], 10.0), Cut::Along(100.0), "no further than the text's end");
        assert_eq!(cut(200.0, 100.0, None, &[50.0], 10.0), Cut::Short, "a match that shows needs no moving");
    }

    #[test]
    fn text_fades_at_the_edges_that_cut_it_off() {
        assert_eq!(strips(100.0, false, false), [(0.0, 100.0, 1.0)], "with nothing cut off, it's all there");
        let right = strips(100.0, false, true);
        assert_eq!(right[..2], [(0.0, 88.0, 1.0), (97.0, 3.0, 0.125)], "the left edge is crisp, and the right fades to its edge");
        assert_eq!(right.last(), Some(&(88.0, 3.0, 0.875)));
        let both = strips(100.0, true, true);
        assert_eq!((both[0], both[1], both.len()), ((12.0, 76.0, 1.0), (0.0, 3.0, 0.125), 9));
        assert_eq!(strips(30.0, true, true)[0], (10.0, 10.0, 1.0), "a small room keeps a middle");
    }

    #[test]
    fn a_row_is_live_from_when_it_became_so() {
        let mut live = Live::default();
        live.keep(&["a", "b"], 100.0);
        live.keep(&["b", "c"], 300.0);
        let all = |live: &Live<&'static str>, now| live.since(now, |row| Some(*row));
        assert_eq!(all(&live, 400.0), [("b", 300.0), ("c", 100.0)], "one that stays keeps its time, one that leaves is gone");
        assert_eq!(live.since(400.0, |row| (*row == "c").then_some(7)), [(7, 100.0)]);
        assert_eq!((live_of(&all(&live, 400.0), &"c"), live_of(&all(&live, 400.0), &"a")), (Some(100.0), None));
        live.keep(&[], 500.0);
        assert_eq!(all(&live, 500.0), []);
    }
}
