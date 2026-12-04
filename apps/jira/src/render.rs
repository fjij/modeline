//! Draws the list, the board and an open issue onto a 2D canvas, with what's shared between the apps.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::RangeInclusive;

use web_sys::{CanvasRenderingContext2d as Ctx, HtmlImageElement};

pub use modeline::draw::*;
use modeline::markdown::Line;
pub use modeline::plan::OpState;

use crate::model::{self, Category, Change, Detail, Edits, FieldIds, Issue, Person};
use crate::view::{self, Column, Field, Heading, IssueRow, ListRow, Rows, CARD_H, COLUMN_HEAD, COMMENT_X, LINE_H, TEXT_X};

pub type Images = HashMap<String, HtmlImageElement>;

const AVATAR: f64 = 18.0;
/// The widest an assignee's name gets in the list.
const WHO_MAX: f64 = 130.0;
/// The widest a row's labels get.
const LABELS_MAX: f64 = 180.0;

/// The colour that stands for a kind of status: grey to do, blue in progress, green done.
fn category_color(t: &Theme, category: Category) -> &'static str {
    match category {
        Category::Todo => t.muted,
        Category::Doing => t.accent,
        Category::Done => t.good,
    }
}

/// Draws the plan, the status line and the hint for an empty screen, over what's there.
pub fn draw_overlay(ctx: &Ctx, f: &Frame, o: &Overlay) {
    modeline::draw::draw_overlay(ctx, f, o, "Jira");
}

/// What shows in place of an issue's key: the key, or for one that isn't written yet, that it's new.
pub fn key_text(issue: &Issue) -> &str {
    if model::is_new(&issue.key) { "new" } else { &issue.key }
}

/// Draws an issue's key, or the mark of a new one in the colour of things waiting to be written.
fn draw_key(ctx: &Ctx, f: &Frame, issue: &Issue, x: f64, mid: f64) {
    let color = if model::is_new(&issue.key) { f.theme.wait } else { f.theme.muted };
    found(ctx, f, key_text(issue), x, mid, color, false);
}

/// A heading's text: its group's title, and how many issues it holds.
pub fn group_text(heading: &Heading) -> String {
    format!("{} · {}", heading.group.title, heading.count)
}

/// A time as how long ago it was, or nothing for no time.
fn ago(iso: &str) -> String {
    if iso.is_empty() { String::new() } else { format!("{} ago", age(iso)) }
}

/// What a details row says its issue has.
pub fn field_text(field: Field, issue: &Issue) -> String {
    match field {
        Field::Created | Field::Updated => ago(&field.value(issue)),
        _ => Some(field.value(issue)).filter(|value| !value.is_empty()).unwrap_or("None".into()),
    }
}

/// Issues being dragged, as the pill that follows the mouse.
pub struct Drag<'a> {
    /// Where the row or card it started as sits now, having moved with the mouse: x, y, width, height.
    pub from: [f64; 4],
    pub mouse: (f64, f64),
    /// How far it has shrunk into its pill, from 0 to 1.
    pub shrunk: f64,
    pub label: &'a str,
    /// How many issues come along.
    pub count: usize,
}

/// Draws what's being dragged: it lifts off the page and shrinks into a pill under the mouse, so what it's
/// over stays in view.
pub fn draw_drag(ctx: &Ctx, f: &Frame, d: &Drag) {
    let t = f.theme;
    set_font(ctx, UI);
    let pill_w = (width(ctx, d.label) + 24.0).clamp(120.0, 360.0);
    let pill = [(d.mouse.0 - 24.0).clamp(4.0, (f.size.0 - pill_w - 4.0).max(4.0)), d.mouse.1 - view::ITEM_H / 2.0, pill_w, view::ITEM_H];
    let between = |from: f64, to: f64| from + (to - from) * d.shrunk;
    let (x, y, w, h) = (between(d.from[0], pill[0]), between(d.from[1], pill[1]), between(d.from[2], pill[2]), between(d.from[3], pill[3]));
    set_shadow(ctx, true);
    rounded(ctx, (x, y, w, h), between(8.0, view::ITEM_H / 2.0), Some(t.surface), Some(t.border));
    set_shadow(ctx, false);
    ctx.set_fill_style_str(t.text);
    text_in(ctx, f, d.label, x + 12.0, y + h / 2.0, w - 24.0);
    // More issues come along than the one in hand.
    if d.count > 1 {
        let label = format!("{} issues", d.count);
        set_font(ctx, STATUS);
        let badge = width(ctx, &label) + 16.0;
        rounded(ctx, (x + w - badge + 6.0, y - 9.0, badge, 18.0), 9.0, Some(t.accent), None);
        ctx.set_fill_style_str(t.on_fill);
        text(ctx, &label, x + w - badge + 14.0, y);
    }
}

/// Lights up where dragged issues would go: a tint, and an outline.
fn draw_target(ctx: &Ctx, f: &Frame, on: (f64, f64, f64, f64)) {
    ctx.set_global_alpha(0.12);
    rounded(ctx, on, 8.0, Some(f.theme.accent), None);
    ctx.set_global_alpha(1.0);
    rounded(ctx, on, 8.0, None, Some(f.theme.accent));
}

pub struct ListScene<'a> {
    /// The rows that are live, the cursor's and the one under the mouse, each with for how long: text too
    /// long for its room goes round.
    pub live: Vec<(usize, f64)>,
    /// What the view found, which the rows point into.
    pub keys: &'a [String],
    /// The issues as they will be once your edits are written.
    pub issues: &'a BTreeMap<String, Issue>,
    pub edits: &'a Edits,
    pub rows: &'a Rows<ListRow>,
    pub titles: &'a [Heading],
    pub folded: &'a BTreeSet<String>,
    pub cursor: Option<usize>,
    pub visual: Option<RangeInclusive<usize>>,
    pub scroll: f64,
    pub images: &'a Images,
    /// The row whose fold arrow the mouse is over.
    pub hover_arrow: Option<usize>,
    /// The rows being dragged, and the group they would go into, as its first and last rows.
    pub dragged: &'a [usize],
    pub target: Option<(usize, usize)>,
}

/// The text search looks through on an issue's row or card: all it shows.
pub fn item_text(issue: &Issue) -> String {
    format!("{} {} {} {} {} {} {}", key_text(issue), issue.assignee.shown(), issue.summary, issue.labels.join(" "), issue.priority, issue.kind, ago(&issue.updated))
}

pub fn draw_list(ctx: &Ctx, f: &Frame, s: &ListScene) {
    let t = f.theme;
    clear(ctx, f);
    // Each column is as wide as its widest text in the whole view, so columns line up and don't shift on scroll.
    set_font(ctx, UI);
    let all = || s.keys.iter().filter_map(|key| s.issues.get(key));
    let widest = |text: &dyn Fn(&Issue) -> String, max: f64| all().map(|issue| width(ctx, &text(issue))).fold(0.0, f64::max).min(max);
    let key_w = widest(&|issue| issue.key.clone(), 160.0);
    let who_w = widest(&|issue| issue.assignee.shown().to_string(), WHO_MAX);
    let right = [widest(&|issue| ago(&issue.updated), 80.0), widest(&|issue| issue.priority.clone(), 100.0), widest(&|issue| issue.labels.join(" "), LABELS_MAX)];
    scroll_by(ctx, f, s.scroll);
    for i in visible(s.rows, s.scroll, f.size.1) {
        let (top, h) = (s.rows.tops[i], s.rows.h(i));
        if Some(i) == s.cursor {
            band(ctx, 0.0, top, f.size.0, h, t.cursor);
        } else if s.visual.as_ref().is_some_and(|v| v.contains(&i)) {
            band(ctx, 0.0, top, f.size.0, h, t.selection);
        }
        set_live(live_of(&s.live, &i));
        match s.rows.rows[i] {
            ListRow::Group(g) => draw_heading(ctx, f, s, i, g, top),
            ListRow::Item(_, at) => {
                if let Some(issue) = s.keys.get(at).and_then(|key| s.issues.get(key)) {
                    draw_item(ctx, f, s, issue, top + h / 2.0, (key_w, who_w), &right);
                }
            }
        }
        // A row being dragged fades where it was.
        if s.dragged.contains(&i) {
            ctx.set_global_alpha(0.7);
            fill(ctx, 0.0, top, f.size.0, h, t.bg);
            ctx.set_global_alpha(1.0);
        }
    }
    if let Some((first, last)) = s.target.filter(|(_, last)| *last < s.rows.rows.len()) {
        draw_target(ctx, f, (4.0, s.rows.tops[first] + 2.0, f.size.0 - 8.0, s.rows.tops[last] + s.rows.h(last) - s.rows.tops[first] - 4.0));
    }
    if let Some(i) = s.cursor.filter(|&i| i < s.rows.rows.len()) {
        fill(ctx, 0.0, s.rows.tops[i], 3.0, s.rows.h(i), t.accent);
    }
    let _ = ctx.set_transform(f.dpr, 0.0, 0.0, f.dpr, 0.0, 0.0);
}

/// A group's heading: its fold arrow, a dot of its colour if it's a status, its title and its count.
fn draw_heading(ctx: &Ctx, f: &Frame, s: &ListScene, i: usize, g: usize, top: f64) {
    let t = f.theme;
    let heading = &s.titles[g];
    let (x, y) = (PAD, top + view::GROUP_H - 14.0);
    set_font(ctx, UI_BOLD);
    draw_arrow(ctx, f, s.folded.contains(&heading.fold), s.hover_arrow == Some(i), x, y);
    let label_x = match heading.group.category {
        Some(category) => {
            rounded(ctx, (x + 16.0, y - 4.0, 8.0, 8.0), 4.0, Some(category_color(t, category)), None);
            x + 30.0
        }
        None => x + 16.0,
    };
    set_font(ctx, UI_BOLD);
    found(ctx, f, &heading.group.title, label_x, y, t.text, false);
    let title_end = label_x + width(ctx, &heading.group.title);
    set_font(ctx, UI);
    ctx.set_fill_style_str(t.muted);
    text(ctx, &heading.count.to_string(), title_end + 8.0, y);
}

/// An issue's row: its key, who has it and its summary, then its labels, priority and age at the right.
fn draw_item(ctx: &Ctx, f: &Frame, s: &ListScene, issue: &Issue, mid: f64, (key_w, who_w): (f64, f64), right: &[f64; 3]) {
    let t = f.theme;
    // An amber bar marks a row with edits waiting to be written.
    if s.edits.contains_key(&issue.key) {
        fill(ctx, 6.0, mid - 9.0, 3.0, 18.0, t.wait);
    }
    set_font(ctx, UI);
    let mut x = f.size.0 - PAD;
    for (label, w, color) in [(ago(&issue.updated), right[0], t.muted), (issue.priority.clone(), right[1], t.muted), (issue.labels.join(" "), right[2], t.accent)] {
        if w > 0.0 {
            found_in(ctx, f, &label, x, mid, w, color, true);
            x -= w + 14.0;
        }
    }
    let key_x = PAD + 28.0;
    draw_key(ctx, f, issue, key_x, mid);
    let avatar_x = key_x + key_w + 14.0;
    draw_person(ctx, f, &issue.assignee, s.images, avatar_x, mid, who_w);
    let title_x = avatar_x + AVATAR + 6.0 + who_w + 14.0;
    set_font(ctx, UI);
    found_in(ctx, f, &issue.summary, title_x, mid, (x - title_x).max(0.0), t.text, false);
}

/// Someone's picture and name, cut to `max` wide. Nobody is grey.
fn draw_person(ctx: &Ctx, f: &Frame, person: &Person, images: &Images, x: f64, mid: f64, max: f64) {
    if !person.is_nobody() {
        draw_avatar(ctx, f, images.get(&person.avatar), x, mid, AVATAR);
    }
    set_font(ctx, UI);
    found_in(ctx, f, person.shown(), x + AVATAR + 6.0, mid, max, f.theme.muted, false);
}

pub struct BoardScene<'a> {
    /// The cards that are live, the cursor's and the one under the mouse, each with for how long: text too
    /// long for its room goes round.
    pub live: Vec<((usize, usize), f64)>,
    pub columns: &'a [Column],
    /// What the view found, which the columns' cards point into.
    pub keys: &'a [String],
    pub issues: &'a BTreeMap<String, Issue>,
    pub edits: &'a Edits,
    /// The column and card the cursor is on.
    pub cursor: Option<(usize, usize)>,
    /// The column whose button for a new issue the mouse is over.
    pub hover_new: Option<usize>,
    /// How far the board is scrolled, across and down.
    pub scroll: (f64, f64),
    pub column_w: f64,
    pub images: &'a Images,
    /// The cards selected besides the cursor's: a column, and its cards from one to another.
    pub selected: Option<(usize, RangeInclusive<usize>)>,
    /// The cards being dragged, and the column they would go into.
    pub dragged: &'a [(usize, usize)],
    pub target: Option<usize>,
}

pub fn draw_board(ctx: &Ctx, f: &Frame, s: &BoardScene) {
    let t = f.theme;
    clear(ctx, f);
    let _ = ctx.translate(-s.scroll.0.round(), 0.0);
    scroll_by(ctx, f, s.scroll.1);
    let (_, board_h) = view::board_size(s.columns, s.column_w);
    // A column reaches the bottom of the screen, or of the tallest column.
    let bottom = board_h.max(f.size.1 + s.scroll.1) - PAD + 4.0;
    for (c, column) in s.columns.iter().enumerate() {
        let x = view::column_x(c, s.column_w);
        let around = (x - 4.0, view::BOARD_TOP, s.column_w + 8.0, bottom - view::BOARD_TOP);
        rounded(ctx, around, 8.0, Some(t.surface), None);
        if s.target == Some(c) {
            draw_target(ctx, f, around);
        }
        let mid = view::BOARD_TOP + COLUMN_HEAD / 2.0;
        let label_x = match column.group.category {
            Some(category) => {
                rounded(ctx, (x + 6.0, mid - 4.0, 8.0, 8.0), 4.0, Some(category_color(t, category)), None);
                x + 20.0
            }
            None => x + 8.0,
        };
        set_font(ctx, SUBHEADING);
        let title = if column.group.title.is_empty() { "Issues" } else { &column.group.title };
        let label = format!("{title} · {}", column.cards.len());
        found_in(ctx, f, &label, label_x, mid, x + s.column_w - label_x - 8.0 - view::NEW_W, t.muted, false);
        // The button that makes an issue in the column, washed over under the mouse.
        let plus = x + s.column_w - view::NEW_W;
        if s.hover_new == Some(c) {
            rounded(ctx, (plus, mid - 11.0, view::NEW_W - 2.0, 22.0), 5.0, Some(HOVER), None);
        }
        set_font(ctx, UI_BOLD);
        ctx.set_fill_style_str(if s.hover_new == Some(c) { t.text } else { t.muted });
        text(ctx, "+", plus + (view::NEW_W - 2.0 - width(ctx, "+")) / 2.0, mid);
        for (i, &card) in column.cards.iter().enumerate() {
            let y = view::card_y(i);
            if y + CARD_H < s.scroll.1 || y > s.scroll.1 + f.size.1 {
                continue;
            }
            if let Some(issue) = s.keys.get(card).and_then(|key| s.issues.get(key)) {
                ctx.set_global_alpha(if s.dragged.contains(&(c, i)) { 0.3 } else { 1.0 });
                let selected = s.selected.as_ref().is_some_and(|(column, cards)| *column == c && cards.contains(&i));
                set_live(live_of(&s.live, &(c, i)));
                draw_card(ctx, f, s, issue, (x, y), s.cursor == Some((c, i)), selected);
                set_live(None);
                ctx.set_global_alpha(1.0);
            }
        }
    }
    let _ = ctx.set_transform(f.dpr, 0.0, 0.0, f.dpr, 0.0, 0.0);
}

/// A card: its key and priority, its summary on up to two lines, and who has it.
fn draw_card(ctx: &Ctx, f: &Frame, s: &BoardScene, issue: &Issue, (x, y): (f64, f64), cursor: bool, selected: bool) {
    let t = f.theme;
    let w = s.column_w;
    let (back, edge) = if cursor { (t.cursor, t.accent) } else if selected { (t.selection, t.accent) } else { (t.bg, t.border) };
    rounded(ctx, (x, y, w, CARD_H), 6.0, Some(back), Some(edge));
    if s.edits.contains_key(&issue.key) {
        fill(ctx, x + 1.0, y + 8.0, 3.0, CARD_H - 16.0, t.wait);
    }
    let (left, inner) = (x + 12.0, w - 24.0);
    set_font(ctx, UI);
    draw_key(ctx, f, issue, left, y + 16.0);
    found_in(ctx, f, &issue.priority, x + w - 12.0, y + 16.0, inner / 2.0, t.muted, true);
    for (k, line) in wrapped(ctx, &issue.summary, inner, 2).iter().enumerate() {
        found_in(ctx, f, line, left, y + 36.0 + k as f64 * LINE_H, inner, t.text, false);
    }
    draw_person(ctx, f, &issue.assignee, s.images, left, y + CARD_H - 14.0, inner * 0.6);
    set_font(ctx, UI);
    found_in(ctx, f, &issue.kind, x + w - 12.0, y + CARD_H - 14.0, inner * 0.3, t.muted, true);
}

/// `text` on lines at most `max` wide, broken at spaces. Past `lines` of them, the last holds all the rest,
/// to be cut short where it's drawn.
fn wrapped(ctx: &Ctx, text: &str, max: f64, lines: usize) -> Vec<String> {
    let mut out: Vec<String> = vec![String::new()];
    for word in text.split_whitespace() {
        let last = out.last_mut().unwrap();
        let longer = if last.is_empty() { word.to_string() } else { format!("{last} {word}") };
        if width(ctx, &longer) <= max || last.is_empty() || out.len() == lines {
            *out.last_mut().unwrap() = longer;
        } else {
            out.push(word.to_string());
        }
    }
    out
}

pub struct IssueScene<'a> {
    /// The rows that are live, the cursor's and the one under the mouse, each with for how long: text too
    /// long for its room goes round.
    pub live: Vec<(usize, f64)>,
    /// The issue as it will be once your edits are written, and those edits.
    pub issue: &'a Issue,
    pub change: Option<&'a Change>,
    /// What Jira has of the issue beyond its row, once it's loaded, and the site's own field ids.
    pub detail: Option<&'a Detail>,
    pub ids: &'a FieldIds,
    pub authors: &'a [(Person, String)],
    pub comments: usize,
    pub rows: &'a Rows<IssueRow>,
    /// The line of text each row shows, if it shows one.
    pub lines: &'a [Option<Line>],
    /// Each row's opacity, as it fades in.
    pub fade: &'a [f64],
    pub folds: &'a BTreeSet<IssueRow>,
    pub cursor: Option<usize>,
    pub visual: Option<RangeInclusive<usize>>,
    pub scroll: f64,
    pub images: &'a Images,
    pub hover_arrow: Option<usize>,
    /// What else under the mouse a click would act on: its row, and where in the row (x, y, width, height).
    pub hover: Option<(usize, [f64; 4])>,
    /// Whether the description and comments are still on their way.
    pub loading: bool,
}

/// Where a details row's value starts.
const VALUE_X: f64 = TEXT_X + 120.0;

pub fn draw_issue(ctx: &Ctx, f: &Frame, s: &IssueScene, now: f64) {
    let t = f.theme;
    clear(ctx, f);
    scroll_by(ctx, f, s.scroll);
    let selected = |i: usize| s.visual.as_ref().is_some_and(|v| v.contains(&i));
    let on_cursor = s.cursor.map(|i| s.rows.unit(i));
    for i in visible(s.rows, s.scroll, f.size.1) {
        set_live(live_of(&s.live, &i));
        let (top, h, mid) = (s.rows.tops[i], s.rows.h(i), s.rows.tops[i] + s.rows.h(i) / 2.0);
        ctx.set_global_alpha(s.fade.get(i).copied().unwrap_or(1.0));
        if on_cursor.as_ref().is_some_and(|unit| unit.contains(&i)) {
            band(ctx, 0.0, top, f.size.0, h, t.cursor);
            fill(ctx, 0.0, top, 3.0, h, t.accent);
        } else if selected(i) {
            band(ctx, 0.0, top, f.size.0, h, t.selection);
        }
        if let Some((_, [x, y, w, h])) = s.hover.filter(|(row, _)| *row == i) {
            fill(ctx, x, top + y, w, h, HOVER);
        }
        match s.rows.rows[i] {
            IssueRow::Title => draw_title(ctx, f, s, top),
            IssueRow::Field(field) => draw_field(ctx, f, s, field, mid),
            IssueRow::Extra(n) => {
                let Some(meta) = s.detail.and_then(|detail| detail.extras().get(n).copied()) else { continue };
                let staged = s.change.and_then(|change| change.fields.get(&meta.id));
                let value = staged.map_or(s.detail.map(|detail| detail.has(&meta.id)).unwrap_or_default(), |set| set.to.shown());
                draw_detail(ctx, f, &meta.name, &value, staged.is_some(), VALUE_X, mid);
            }
            row @ (IssueRow::Description | IssueRow::Comments) => {
                let label = if row == IssueRow::Description { "Description".to_string() } else { format!("Comments · {}", s.comments) };
                let y = top + h - 16.0;
                if row == IssueRow::Description && s.change.is_some_and(|change| change.description.is_some()) {
                    fill(ctx, 6.0, y - 9.0, 3.0, 18.0, t.wait);
                }
                set_font(ctx, UI_BOLD);
                draw_arrow(ctx, f, s.folds.contains(&row), s.hover_arrow == Some(i), PAD, y);
                set_font(ctx, HEADING);
                found(ctx, f, &label, TEXT_X, y, t.text, false);
            }
            row @ (IssueRow::Text(..) | IssueRow::DraftLine(..)) => {
                if let Some(line) = s.lines.get(i).and_then(Option::as_ref) {
                    draw_line(ctx, f, line, if matches!(row, IssueRow::Text(0, _)) { TEXT_X } else { COMMENT_X }, top);
                }
            }
            IssueRow::Empty => {
                set_font(ctx, UI);
                ctx.set_fill_style_str(t.muted);
                text(ctx, "No description", TEXT_X, mid);
            }
            IssueRow::Author(c) => {
                let Some((author, at)) = s.authors.get(c) else { continue };
                let y = top + h - 13.0;
                // A comment you've changed or are deleting is marked as waiting to be written.
                let id = s.detail.and_then(|detail| detail.comments.get(c)).map(|comment| &comment.id);
                if s.change.zip(id).is_some_and(|(change, id)| change.edited.contains_key(id) || change.deleted.contains(id)) {
                    fill(ctx, 6.0, y - 9.0, 3.0, 18.0, t.wait);
                }
                draw_avatar(ctx, f, s.images.get(&author.avatar), TEXT_X, y, AVATAR);
                set_font(ctx, UI_BOLD);
                found(ctx, f, &author.name, COMMENT_X, y, t.text, false);
                let name_end = COMMENT_X + width(ctx, &author.name);
                set_font(ctx, UI);
                found(ctx, f, &ago(at), name_end + 10.0, y, t.muted, false);
                if s.folds.contains(&IssueRow::Author(c)) {
                    ctx.set_fill_style_str(t.muted);
                    text(ctx, "…", name_end + 20.0 + width(ctx, &ago(at)), y);
                }
            }
            IssueRow::Draft(_) => {
                let y = top + h - 13.0;
                fill(ctx, TEXT_X + 7.0, y - 9.0, 3.0, 18.0, t.wait);
                set_font(ctx, UI_BOLD);
                found(ctx, f, "Your comment", COMMENT_X, y, t.wait, false);
                let end = COMMENT_X + width(ctx, "Your comment");
                set_font(ctx, UI);
                found(ctx, f, "not written yet", end + 10.0, y, t.muted, false);
            }
            IssueRow::Compose => {
                rounded(ctx, (COMMENT_X, top + 12.0, f.size.0 - COMMENT_X - PAD, h - 20.0), 6.0, Some(t.surface), Some(t.border));
                set_font(ctx, UI);
                ctx.set_fill_style_str(t.muted);
                text(ctx, COMPOSE, COMMENT_X + 12.0, top + 12.0 + (h - 20.0) / 2.0);
            }
        }
    }
    ctx.set_global_alpha(1.0);
    if s.loading {
        // Bars where the description and comments will be.
        let (top, wide) = (s.rows.height + 28.0, f.size.0 - TEXT_X - PAD);
        let bars: Vec<_> = [0.3, 0.9, 0.75, 0.82, 0.4].iter().enumerate().map(|(k, part)| (TEXT_X, top + k as f64 * 24.0, wide * part, 12.0)).collect();
        shimmer(ctx, f, now, &bars);
    }
    let _ = ctx.set_transform(f.dpr, 0.0, 0.0, f.dpr, 0.0, 0.0);
}

/// What the box after an issue's comments says.
pub const COMPOSE: &str = "Write a comment";

/// The issue's summary, with its key and type under it and its status at the right.
fn draw_title(ctx: &Ctx, f: &Frame, s: &IssueScene, top: f64) {
    let t = f.theme;
    let issue = s.issue;
    set_font(ctx, STATUS);
    let pill_w = width(ctx, &issue.status) + 20.0;
    let pill = (f.size.0 - PAD - pill_w, top + 16.0, pill_w, 22.0);
    rounded(ctx, pill, 11.0, Some(category_color(t, issue.category)), None);
    ctx.set_fill_style_str(t.on_fill);
    text(ctx, &issue.status, pill.0 + 10.0, top + 27.0);
    set_font(ctx, TITLE);
    if s.change.is_some_and(|change| change.summary.is_some()) {
        fill(ctx, 6.0, top + 16.0, 3.0, 22.0, t.wait);
    }
    draw_in(ctx, f, &issue.summary, TEXT_X, top + 27.0, pill.0 - TEXT_X - 16.0, false, &|title, x| {
        mark_matches(ctx, f, title, x, top + 12.0, 28.0);
        ctx.set_fill_style_str(t.text);
        text(ctx, title, x, top + 27.0);
    });
    set_font(ctx, UI);
    found(ctx, f, &subtitle(issue), TEXT_X, top + 56.0, t.muted, false);
}

/// What sits under an issue's summary.
pub fn subtitle(issue: &Issue) -> String {
    [key_text(issue), issue.kind.as_str(), issue.parent.as_str()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// A details row: the field's name, and what the issue has for it. One you've changed is amber.
fn draw_field(ctx: &Ctx, f: &Frame, s: &IssueScene, field: Field, mid: f64) {
    let t = f.theme;
    // A row set the general way shows what it's set to.
    let staged = s.change.zip(view::field_id(field, s.ids, s.detail)).and_then(|(change, id)| change.fields.get(&id));
    let changed = staged.is_some()
        || s.change.is_some_and(|change| match field {
            Field::Status => change.status.is_some(),
            Field::Assignee => change.assignee.is_some(),
            Field::Priority => change.priority.is_some(),
            Field::Sprint => change.sprint.is_some(),
            Field::Labels => !change.labels.is_empty(),
            Field::Components => !change.components.is_empty(),
            Field::Versions => !change.versions.is_empty(),
            _ => false,
        });
    let value = staged.map_or(field_text(field, s.issue), |set| Some(set.to.shown()).filter(|value| !value.is_empty()).unwrap_or("None".into()));
    let person = match field {
        Field::Assignee => Some(&s.issue.assignee),
        Field::Reporter if staged.is_none() => Some(&s.issue.reporter),
        _ => None,
    };
    let x = match person.filter(|person| !person.is_nobody()) {
        Some(person) => {
            draw_avatar(ctx, f, s.images.get(&person.avatar), VALUE_X, mid, AVATAR);
            VALUE_X + AVATAR + 6.0
        }
        None => VALUE_X,
    };
    if field == Field::Status {
        rounded(ctx, (x, mid - 4.0, 8.0, 8.0), 4.0, Some(category_color(t, s.issue.category)), None);
    }
    draw_detail(ctx, f, field.label(), &value, changed, if field == Field::Status { x + 14.0 } else { x }, mid);
}

/// A details row: the field's name, then what it holds from `x`, in amber with a mark when it's changed.
fn draw_detail(ctx: &Ctx, f: &Frame, label: &str, value: &str, changed: bool, x: f64, mid: f64) {
    let t = f.theme;
    if changed {
        fill(ctx, 6.0, mid - 9.0, 3.0, 18.0, t.wait);
    }
    set_font(ctx, UI);
    found_in(ctx, f, label, TEXT_X, mid, VALUE_X - TEXT_X - 8.0, t.muted, false);
    let value = if value.is_empty() { "None" } else { value };
    let color = if changed { t.wait } else if value == "None" { t.muted } else { t.text };
    found_in(ctx, f, value, x, mid, f.size.0 - x - PAD, color, false);
}

/// A list loading for the first time: bars where its rows will be.
pub fn draw_list_skeleton(ctx: &Ctx, f: &Frame, now: f64) {
    clear(ctx, f);
    let mut bars = Vec::new();
    for (group, rows) in [3, 2].into_iter().enumerate() {
        let top = view::TOP_H + group as f64 * (view::GROUP_H + 3.0 * view::ITEM_H);
        bars.push((PAD + 16.0, top + view::GROUP_H - 19.0, 90.0, 10.0));
        for (row, part) in [0.3, 0.2, 0.26].iter().take(rows).enumerate() {
            let mid = top + view::GROUP_H + (row as f64 + 0.5) * view::ITEM_H;
            bars.extend([(PAD + 28.0, mid - 5.0, 60.0, 10.0), (130.0, mid - 8.0, 16.0, 16.0), (154.0, mid - 5.0, 70.0, 10.0)]);
            bars.extend([(260.0, mid - 5.0, f.size.0 * part, 10.0), (f.size.0 - PAD - 40.0, mid - 5.0, 40.0, 10.0)]);
        }
    }
    shimmer(ctx, f, now, &bars);
}

/// A board loading for the first time: columns of cards-to-be.
pub fn draw_board_skeleton(ctx: &Ctx, f: &Frame, now: f64) {
    let t = f.theme;
    clear(ctx, f);
    let w = view::column_w(f.size.0, 3);
    let mut bars = Vec::new();
    for (c, cards) in [3, 2, 1].into_iter().enumerate() {
        let x = view::column_x(c, w);
        rounded(ctx, (x - 4.0, view::BOARD_TOP, w + 8.0, f.size.1 - view::BOARD_TOP - PAD), 8.0, Some(t.surface), None);
        bars.push((x + 8.0, view::BOARD_TOP + 13.0, 90.0, 10.0));
        for i in 0..cards {
            let y = view::card_y(i);
            rounded(ctx, (x, y, w, CARD_H), 6.0, Some(t.bg), Some(t.border));
            bars.extend([(x + 12.0, y + 11.0, 56.0, 10.0), (x + 12.0, y + 32.0, w * 0.7, 10.0), (x + 12.0, y + CARD_H - 21.0, 16.0, 16.0), (x + 36.0, y + CARD_H - 18.0, 70.0, 10.0)]);
        }
    }
    shimmer(ctx, f, now, &bars);
}

/// An issue the views didn't find, still loading: bars where its title, details and text will be.
pub fn draw_issue_skeleton(ctx: &Ctx, f: &Frame, now: f64) {
    clear(ctx, f);
    let wide = f.size.0 - TEXT_X - PAD;
    let mut bars = vec![(TEXT_X, 16.0, 420.0_f64.min(wide), 22.0), (TEXT_X, 50.0, 160.0, 12.0)];
    bars.extend((0..view::FIELDS.len()).flat_map(|k| {
        let mid = view::TITLE_H + (k as f64 + 0.5) * view::FIELD_H;
        [(TEXT_X, mid - 5.0, 70.0, 10.0), (VALUE_X, mid - 5.0, 90.0 + (k % 3) as f64 * 30.0, 10.0)]
    }));
    let top = view::TITLE_H + view::FIELDS.len() as f64 * view::FIELD_H + 28.0;
    bars.extend([0.3, 0.9, 0.75, 0.82, 0.4].iter().enumerate().map(|(k, part)| (TEXT_X, top + k as f64 * 24.0, wide * part, 12.0)));
    shimmer(ctx, f, now, &bars);
}
