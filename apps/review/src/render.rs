//! Draws the inbox, a PR and the write plan onto a 2D canvas.

use modeline::markdown;
use std::collections::{BTreeSet, HashMap};
use std::ops::RangeInclusive;

use web_sys::{CanvasRenderingContext2d as Ctx, HtmlImageElement};

use modeline::anim;
pub use modeline::draw::*;
pub use modeline::plan::OpState;
use crate::diff::Kind;
use crate::tree;
use crate::model::{avatar_of, Comment, Decision, Draft, Edits, Event, File, Inbox, Notification, Owned, Pr, Requests, Review, Subscription, Verdict, Transition, Status};
use crate::owners::Need;
use crate::view::{self, files, InboxRow, Row, Rows, BOX_GAP, BOX_PAD, LINE_H, REVIEWERS_LINE_H};

/// Old and new line numbers and the +/- sign, in characters.
const GUTTER_COLS: f64 = 12.0;

/// Where the diff's code starts, and how many characters fit after it.
pub fn code_x(char_w: f64) -> f64 {
    PAD + GUTTER_COLS * char_w
}

pub fn code_cols(width: f64, char_w: f64) -> usize {
    (((width - code_x(char_w) - PAD) / char_w).floor() as usize).max(20)
}

/// How wide a comment box's text can be.
pub fn box_text_w(width: f64, char_w: f64) -> f64 {
    width - PAD - code_x(char_w) - 2.0 * BOX_PAD
}

/// Where the cursor on row `i` is drawn: a border around a comment, draft or review box when it's on the box's
/// first line, or otherwise a bar beside its row, which is highlighted.
fn cursor_rect(width: f64, char_w: f64, rows: &Rows<Row>, i: usize) -> Cursor {
    let span = view::selection(rows, i);
    let top = rows.tops[*span.start()];
    let h = rows.tops[*span.end()] + rows.h(*span.end()) - top;
    let cx = code_x(char_w);
    match rows.rows[i] {
        Row::Thread(_, 0) | Row::Note(_, 0) | Row::Draft(_) | Row::Verdict | Row::Compose => {
            Cursor::Border((cx, top + BOX_GAP, width - PAD - cx, h - 2.0 * BOX_GAP))
        }
        // Inside a comment's box, the bar is drawn with the line, at the box's edge.
        Row::Thread(..) | Row::Note(..) => Cursor::Bar((cx + 1.0, top, 0.0, 0.0)),
        _ => Cursor::Bar((0.0, top, 3.0, h)),
    }
}

enum Cursor {
    Border((f64, f64, f64, f64)),
    Bar((f64, f64, f64, f64)),
}

/// Where a comment box's text starts, from its row's top.
pub const BOX_TEXT_Y: f64 = BOX_GAP + BOX_PAD;

pub struct InboxScene<'a> {
    pub inbox: &'a Inbox,
    pub rows: &'a Rows<InboxRow>,
    /// Each group's heading.
    pub titles: &'a [view::Heading],
    /// The titles of the groups folded to their headings.
    pub folded: &'a BTreeSet<String>,
    /// None when nothing is selected.
    pub cursor: Option<usize>,
    pub visual: Option<RangeInclusive<usize>>,
    pub scroll: f64,
    pub edits: &'a Edits,
    /// The ids of the rows that will leave their section once your edits are written.
    pub leaving: BTreeSet<String>,
    /// The rows that are live, the cursor's and the one under the mouse, each with for how long: text too
    /// long for its room goes round.
    pub live: Vec<(usize, f64)>,
    /// Where the rows being dragged would land: above this row, or below it.
    pub drop: Option<(usize, bool)>,
    /// The row being dragged: where its top is now, where the mouse is across the page, and how far it has
    /// shrunk into the pill that follows the mouse, from 0 to 1.
    pub dragged: Option<(usize, f64, f64, f64)>,
    /// Every row that moves with it: just it, or the PRs selected with it.
    pub drag_group: Vec<usize>,
    /// The files you own in each PR.
    pub owned: &'a HashMap<String, Owned>,
    /// The code owners each PR needs approvals from.
    pub needs: &'a HashMap<String, Vec<Need>>,
    /// Show stats for owned files only.
    pub owned_only: bool,
    /// Profile pictures and comment images by URL; pictures still loading show as a grey circle.
    pub images: &'a HashMap<String, HtmlImageElement>,
    /// The heading whose fold arrow the mouse is over.
    pub hover_arrow: Option<usize>,
    /// Whether to say, under the strip of tabs, that the showing section has nothing in it.
    pub nothing: bool,
    /// The strip of tabs, when the sections are tabs.
    pub tabs: Option<modeline::tabs::Scene<'a>>,
}

pub struct PrScene<'a> {
    pub pr: &'a Pr,
    /// The rows that are live, the cursor's and the one under the mouse, each with for how long: text too
    /// long for its room goes round.
    pub live: Vec<(usize, f64)>,
    /// The file header whose fold arrow the mouse is over.
    pub hover_arrow: Option<usize>,
    /// What else under the mouse a click would act on: its row, then where it is from the row's top left
    /// and its size.
    pub hover: Option<(usize, [f64; 4])>,
    pub rows: &'a Rows<Row>,
    /// Each row's opacity, for rows fading in.
    pub fade: &'a [f64],
    /// Whether the diff has the keyboard, not the file tree: its cursor only shows as one then.
    pub focused: bool,
    /// None while the editor is open: it's the selection then.
    pub cursor: Option<usize>,
    pub visual: Option<RangeInclusive<usize>>,
    pub scroll: f64,
    pub review: Option<&'a Review>,
    /// A change to where the PR stands, waiting to be written.
    pub transition: Option<Transition>,
    /// What of it you've edited, like "description · 1 comment".
    pub rewritten: Option<String>,
    pub folds: &'a view::Folds,
    /// While the editor is open: the draft it writes, or None for your review's message.
    pub editing: Option<Option<&'a Draft>>,
    /// The lines of a comment the editor stands in for while they're edited where they are: the comment's
    /// box by its first row, and the first and last of the box's lines.
    pub inline: Option<(Row, usize, usize)>,
    /// The comment line the editor sits under for a new line: the box's first row, the line, and how tall the
    /// editor is.
    pub below: Option<(Row, usize, f64)>,
    pub owned_only: bool,
    /// Profile pictures and comment images by URL.
    pub images: &'a HashMap<String, HtmlImageElement>,
    pub measure: markdown::Measure<'a>,
    /// The PR's reviewers and code owners.
    pub reviewers: &'a [view::Entry],
    /// A subscription change waiting to be written: subscribe (true) or unsubscribe (false).
    pub subscribing: Option<Subscription>,
    /// The threads you've resolved or unresolved, waiting to be written.
    pub resolving: &'a [usize],
    /// The files, threads and comments you've dealt with, each by its first row.
    pub dealt: &'a BTreeSet<Row>,
    /// When you last looked at this PR before now, and who you are: what others did since shows as new.
    pub since: Option<&'a str>,
    pub me: &'a str,
}

/// Draws the plan, the status line and the hint for an empty screen, over what's there.
pub fn draw_overlay(ctx: &Ctx, f: &Frame, o: &Overlay) {
    modeline::draw::draw_overlay(ctx, f, o, "GitHub");
}

/// Draws the active filters right-aligned at `x`, in the colour of the numbers they change. Returns the width used.
fn draw_filters(ctx: &Ctx, f: &Frame, owned_only: bool, x: f64, mid: f64) -> f64 {
    if !owned_only {
        return 0.0;
    }
    let label = "filter: files you own";
    set_font(ctx, UI_BOLD);
    ctx.set_fill_style_str(f.theme.accent);
    right_text(ctx, label, x, mid);
    set_font(ctx, UI);
    width(ctx, label) + 16.0
}

/// A group heading's text: its title, and how many rows it holds.
pub fn group_text(heading: &view::Heading) -> String {
    format!("{} · {}", heading.title, heading.count)
}

/// Draws where a PR stands as a pill in GitHub's colours, starting at `x`: all of it, or just its `word`.
/// Returns the pill's width.
fn draw_status(ctx: &Ctx, f: &Frame, status: &Status, word: bool, x: f64, mid: f64) -> f64 {
    let t = f.theme;
    let color = match status.word() {
        "Merged" => t.merged,
        "Closed" => t.bad,
        "Draft" => t.muted,
        _ => t.good,
    };
    let label = if word { status.word().to_string() } else { status.label() };
    let (font, h, pad) = if word { (STATUS, 18.0, 8.0) } else { (UI_BOLD, 22.0, 10.0) };
    set_font(ctx, font);
    let w = width(ctx, &label) + 2.0 * pad;
    rounded(ctx, (x, mid - h / 2.0, w, h), h / 2.0, Some(color), None);
    // A match shows as an underline in the label's colour, which reads on every pill.
    for m in f.query.map(|q| view::matches(&label, q)).unwrap_or_default() {
        fill(ctx, x + pad + width(ctx, &label[..m.start]), mid + h / 2.0 - 4.0, width(ctx, &label[m]), 2.0, t.on_fill);
    }
    ctx.set_fill_style_str(t.on_fill);
    text(ctx, &label, x + pad, mid);
    w
}

/// What the empty box after a PR's conversation says.
pub const COMPOSE: &str = "Write a comment";

/// Draws inbox row `i` with its top at `top`.
fn draw_inbox_row(ctx: &Ctx, f: &Frame, s: &InboxScene, i: usize, top: f64, widths: &[f64; COLUMNS], (author_w, status_w): (f64, f64)) {
    let t = f.theme;
    let h = s.rows.h(i);
    match s.rows.rows[i] {
        InboxRow::Group(g) => {
            let heading = &s.titles[g];
            let folded = s.folded.contains(&heading.title);
            let label = group_text(heading);
            // Sections are big and dark; the groups of notifications inside one are small and grey.
            let (font, color, size) = if heading.depth == 0 { (HEADING, t.text, 22.0) } else { (SUBHEADING, t.muted, LINE_H) };
            // An open heading with nothing under it is taller, with room for a line that says so.
            let own = if heading.depth == 0 { view::GROUP_H } else { view::SUBGROUP_H };
            let (x, y) = (PAD, top + own - 14.0);
            if h > own {
                set_font(ctx, UI);
                ctx.set_fill_style_str(t.muted);
                text(ctx, "Nothing here", x + 16.0, top + own + (h - own) / 2.0);
            }
            set_font(ctx, UI_BOLD);
            draw_arrow(ctx, f, folded, s.hover_arrow == Some(i), x, y);
            set_font(ctx, font);
            mark_matches(ctx, f, &label, x + 16.0, y - size / 2.0, size);
            ctx.set_fill_style_str(color);
            text(ctx, &label, x + 16.0, y);
            let source = &heading.source;
            if !source.is_empty() {
                let label_end = x + 16.0 + width(ctx, &label);
                set_font(ctx, UI);
                draw_in(ctx, f, source, f.size.0 - PAD, y, f.size.0 - PAD - label_end - 32.0, true, &|source, x| {
                    mark_matches(ctx, f, source, x, y - LINE_H / 2.0, LINE_H);
                    // Qualifier names are grey and their values dark, to tell "author:" from "@me".
                    let mut piece_x = x;
                    for (piece, is_value) in view::qualifier_pieces(source) {
                        ctx.set_fill_style_str(if is_value { t.text } else { t.muted });
                        text(ctx, piece, piece_x, y);
                        piece_x += width(ctx, piece);
                    }
                });
            }
        }
        InboxRow::Item(n) => draw_notification(ctx, f, s, n, widths, (author_w, status_w), top + h / 2.0),
    }
}

pub fn draw_inbox(ctx: &Ctx, f: &Frame, s: &InboxScene) {
    let t = f.theme;
    clear(ctx, f);
    // Each column is as wide as its widest label in the whole inbox, so columns line up and don't shift on scroll.
    let mut widths = [0.0; COLUMNS];
    for n in 0..s.inbox.notifications.len() {
        for (w, column) in widths.iter_mut().zip(columns(f, s, n)) {
            set_font(ctx, if column.bold { UI_BOLD } else { UI });
            *w = width(ctx, &column.label).max(*w);
        }
    }
    // Authors get one shared width too, so titles start in the same place.
    set_font(ctx, UI);
    let authors = s.inbox.summaries.values().map(|sum| &sum.author).chain(s.inbox.issue_authors.values().map(|a| &a.login));
    let author_w = authors.map(|login| width(ctx, login)).fold(0.0, f64::max).min(AUTHOR_MAX);
    scroll_by(ctx, f, s.scroll);
    set_font(ctx, STATUS);
    let status_w = s.inbox.summaries.values().map(|sum| width(ctx, sum.status().word()) + 16.0).fold(0.0, f64::max);
    let row = |i: usize, top: f64| draw_inbox_row(ctx, f, s, i, top, &widths, (author_w, status_w));
    for i in visible(s.rows, s.scroll, f.size.1) {
        let (top, h) = (s.rows.tops[i], s.rows.h(i));
        if Some(i) == s.cursor {
            band(ctx, 0.0, top, f.size.0, h, t.cursor);
        } else if s.visual.as_ref().is_some_and(|v| v.contains(&i)) {
            band(ctx, 0.0, top, f.size.0, h, t.selection);
        }
        set_live(live_of(&s.live, &i));
        row(i, top);
        set_live(None);
        // The row being dragged fades where it was.
        if s.dragged.is_some() && s.drag_group.contains(&i) {
            ctx.set_global_alpha(0.7);
            fill(ctx, 0.0, top, f.size.0, h, t.bg);
            ctx.set_global_alpha(1.0);
        }
    }
    if s.nothing {
        set_font(ctx, UI);
        ctx.set_fill_style_str(t.muted);
        text(ctx, "Nothing here", PAD + 16.0, view::TOP_H + view::TABS_H + view::EMPTY_H / 2.0);
    }
    if let Some((i, above)) = s.drop.filter(|(i, _)| *i < s.rows.rows.len()) {
        // PRs dropped on a heading go in under it, so the heading lights up. Anything else lands on a line.
        let prs = s.dragged.is_some_and(|(from, ..)| matches!(s.rows.rows.get(from), Some(InboxRow::Item(_))));
        if prs && matches!(s.rows.rows[i], InboxRow::Group(_)) {
            let on = (4.0, s.rows.tops[i] + 2.0, f.size.0 - 8.0, s.rows.h(i) - 4.0);
            ctx.set_global_alpha(0.12);
            rounded(ctx, on, 8.0, Some(t.accent), None);
            ctx.set_global_alpha(1.0);
            rounded(ctx, on, 8.0, None, Some(t.accent));
        } else {
            let y = s.rows.tops[i] + if above { 0.0 } else { s.rows.h(i) };
            fill(ctx, PAD, y - 1.0, f.size.0 - 2.0 * PAD, 2.0, t.accent);
        }
    }
    if let Some(i) = s.cursor.filter(|&i| i < s.rows.rows.len()) {
        fill(ctx, 0.0, s.rows.tops[i], 3.0, s.rows.h(i), t.accent);
    }
    // The strip of tabs stays put over the rows, and under what's being dragged.
    if let Some(tabs) = &s.tabs {
        modeline::tabs::draw_tabs(ctx, f, tabs);
        scroll_by(ctx, f, s.scroll);
    }
    // The dragged row lifts off the page and shrinks into a pill that follows the mouse, so what it's over
    // stays in view.
    if let Some((i, top, mouse_x, shrunk)) = s.dragged.filter(|(i, ..)| *i < s.rows.rows.len()) {
        let h = s.rows.h(i);
        let label = match s.rows.rows[i] {
            InboxRow::Item(n) => format!("{}  {}", item_name(&s.inbox.notifications[n]), s.inbox.notifications[n].title),
            InboxRow::Group(g) => s.titles[g].title.clone(),
        };
        set_font(ctx, UI);
        let pill_w = (width(ctx, &label) + 24.0).clamp(120.0, 360.0);
        let pill_x = (mouse_x - 24.0).clamp(4.0, (f.size.0 - pill_w - 4.0).max(4.0));
        let between = |from: f64, to: f64| from + (to - from) * shrunk;
        let (x, y, w, pill_h) = (between(4.0, pill_x), between(top, top + (h - view::ITEM_H) / 2.0), between(f.size.0 - 8.0, pill_w), between(h, view::ITEM_H));
        let radius = between(8.0, view::ITEM_H / 2.0);
        set_shadow(ctx, true);
        rounded(ctx, (x, y, w, pill_h), radius, Some(t.surface), None);
        set_shadow(ctx, false);
        // The row shows inside it until it's half shrunk, then the pill's label does.
        ctx.save();
        rounded(ctx, (x, y, w, pill_h), radius, None, None);
        ctx.clip();
        if shrunk < 0.5 {
            row(i, top);
        } else {
            set_font(ctx, UI);
            ctx.set_fill_style_str(t.text);
            text_in(ctx, f, &label, x + 12.0, y + pill_h / 2.0, w - 24.0);
        }
        ctx.restore();
        // More rows come along than the one in hand.
        if s.drag_group.len() > 1 {
            let label = format!("{} PRs", s.drag_group.len());
            set_font(ctx, STATUS);
            let badge = width(ctx, &label) + 16.0;
            rounded(ctx, (x + w - badge + 6.0, y - 9.0, badge, 18.0), 9.0, Some(t.accent), None);
            ctx.set_fill_style_str(t.on_fill);
            text(ctx, &label, x + w - badge + 14.0, y);
        }
    }
    let _ = ctx.set_transform(f.dpr, 0.0, 0.0, f.dpr, f.dpr * f.left, 0.0);
}

const COLUMNS: usize = 8;

struct Column<'a> {
    label: String,
    color: &'a str,
    bold: bool,
}

/// A notification's right-hand columns, from the right edge inward. Empty labels keep their place.
/// A notification's short name: its repo, and PR or issue number if it has one.
/// The room an inbox row's name has.
pub const NAME_W: f64 = 130.0;

pub fn item_name(note: &Notification) -> String {
    let repo = note.repo.rsplit('/').next().unwrap_or(&note.repo);
    match note.pr.or(note.issue) {
        Some(number) => format!("{repo}#{number}"),
        None => repo.to_string(),
    }
}

/// Who opened the PR or issue a notification is about, and their picture's URL.
fn author_of<'a>(s: &'a InboxScene, note: &Notification) -> Option<(&'a str, &'a str)> {
    let pr = note.key().and_then(|k| s.inbox.summaries.get(&k)).map(|p| (p.author.as_str(), p.avatar.as_str()));
    pr.or_else(|| note.issue_key().and_then(|k| s.inbox.issue_authors.get(&k)).map(|a| (a.login.as_str(), a.avatar.as_str())))
}

/// All the text a notification's row shows, for search.
pub fn item_text(f: &Frame, s: &InboxScene, n: usize) -> String {
    let note = &s.inbox.notifications[n];
    let author = author_of(s, note).map_or("", |(login, _)| login);
    let columns = columns(f, s, n);
    let labels = columns.iter().rev().map(|c| c.label.as_str()).filter(|l| !l.is_empty());
    let status = note.key().and_then(|k| s.inbox.summaries.get(&k)).map_or("", |sum| sum.status().word());
    [item_name(note).as_str(), author, status, &note.title].into_iter().chain(labels).collect::<Vec<_>>().join(" ")
}

fn columns<'a>(f: &Frame<'a>, s: &InboxScene, n: usize) -> [Column<'a>; COLUMNS] {
    let t = f.theme;
    let note = &s.inbox.notifications[n];
    let key = note.key();
    let done = s.edits.done.contains(&note.id);
    let summary = key.as_ref().and_then(|k| s.inbox.summaries.get(k));
    let column = |label: &str, color| Column { label: label.to_string(), color, bold: false };
    let (ci, deletions, additions, files_changed, state) = match summary {
        None => (column("", t.muted), column("", t.muted), column("", t.muted), column("", t.muted), column("", t.muted)),
        Some(sum) => {
            let ci = match sum.ci.as_deref() {
                Some("SUCCESS") => column("●", t.good),
                Some("FAILURE" | "ERROR") => column("●", t.bad),
                Some(_) => column("●", t.wait),
                None => column("", t.muted),
            };
            let mine = key.as_ref().and_then(|k| s.owned.get(k)).copied().unwrap_or_default();
            // Only the first 100 files are fetched, so owned counts on bigger PRs are too low.
            let under = if sum.changes.len() < sum.files as usize { "*" } else { "" };
            let (adds, dels, files_changed) = if s.owned_only {
                (
                    format!("+{}{under}", view::short(mine.additions)),
                    format!("−{}{under}", view::short(mine.deletions)),
                    column(&format!("{}{under}", files(mine.files)), t.accent),
                )
            } else {
                (format!("+{}", view::short(sum.additions)), format!("−{}", view::short(sum.deletions)), column(&files(sum.files as usize), t.muted))
            };
            let waiting: Vec<&Need> = key.as_ref().and_then(|k| s.needs.get(k)).into_iter().flatten().filter(|n| !n.approved).collect();
            let me = &s.inbox.me;
            let on_you = sum.author != me.login && waiting.iter().any(|n| n.includes(&me.names()));
            let state = match (sum.state.as_str(), sum.draft, sum.decision.as_deref()) {
                // The pill before the title says these.
                ("MERGED" | "CLOSED", ..) | (_, true, _) => column("", t.muted),
                _ if sum.queued => column("in merge queue", t.muted),
                _ if sum.auto_merge => column("auto-merge on", t.muted),
                // A code owner group you're in is still waiting.
                _ if on_you => column("needs you", t.accent),
                // GitHub can call a PR approved before every code owner has approved it.
                (_, _, Some("APPROVED")) if !waiting.is_empty() => column("needs owners", t.muted),
                (_, _, Some("APPROVED")) => column("approved", t.muted),
                (_, _, Some("CHANGES_REQUESTED")) => column("changes requested", t.muted),
                _ => column("", t.muted),
            };
            (ci, column(&dels, t.bad), column(&adds, t.good), files_changed, state)
        }
    };
    let bold = |label: &str| Column { label: label.to_string(), color: t.accent, bold: true };
    [
        column(&age(&note.updated_at), t.muted),
        ci,
        deletions,
        additions,
        files_changed,
        state,
        bold(&pending_label(s.edits, key.as_deref())),
        bold(if done { "done" } else { "" }),
    ]
}

fn draw_notification(ctx: &Ctx, f: &Frame, s: &InboxScene, n: usize, widths: &[f64; COLUMNS], (author_w, status_w): (f64, f64), mid: f64) {
    let t = f.theme;
    let note = &s.inbox.notifications[n];
    // An amber bar marks a row with edits waiting to be written.
    if s.edits.done.contains(&note.id) || !pending_label(s.edits, note.key().as_deref()).is_empty() {
        fill(ctx, 6.0, mid - 9.0, 3.0, 18.0, t.wait);
    }
    // Marked done and about to leave a search look the same: on their way out.
    let done = s.edits.done.contains(&note.id) || s.leaving.contains(&note.id);
    ctx.set_global_alpha(if done { 0.4 } else { 1.0 });
    if note.unread {
        ctx.set_fill_style_str(t.accent);
        ctx.begin_path();
        let _ = ctx.arc(PAD + 3.0, mid, 3.5, 0.0, std::f64::consts::TAU);
        ctx.fill();
    }

    let mut x = f.size.0 - PAD;
    for (column, &w) in columns(f, s, n).iter().zip(widths) {
        if w > 0.0 {
            set_font(ctx, if column.bold { UI_BOLD } else { UI });
            found(ctx, f, &column.label, x, mid, column.color, true);
            x -= w + 14.0;
        }
    }

    let name = item_name(note);
    set_font(ctx, UI);
    let name_x = PAD + 14.0;
    // A name too long for its column goes round on the cursor's row and under the mouse. Elsewhere a search
    // match in the cut-off part is brought into view.
    found_in(ctx, f, &name, name_x, mid, NAME_W, t.muted, false);
    let avatar_x = name_x + 140.0;
    let author_x = avatar_x + AVATAR + 6.0;
    if let Some((login, avatar)) = author_of(s, note) {
        draw_avatar(ctx, f, s.images.get(avatar), avatar_x, mid, AVATAR);
        set_font(ctx, UI);
        found_in(ctx, f, login, author_x, mid, author_w, t.muted, false);
    }
    // Where the PR stands, in a column of its own so titles line up.
    let status_x = author_x + author_w + 14.0;
    if let Some(summary) = note.key().and_then(|k| s.inbox.summaries.get(&k)) {
        draw_status(ctx, f, &summary.status(), true, status_x, mid);
    }
    set_font(ctx, UI);
    let title_x = status_x + status_w + 10.0;
    let title_w = found_in(ctx, f, &note.title, title_x, mid, (x - title_x).max(0.0), t.text, false);
    if done {
        fill(ctx, title_x, mid, title_w, 1.0, t.text);
    }
    ctx.set_global_alpha(1.0);
}

const AVATAR: f64 = 18.0;
const AUTHOR_MAX: f64 = 120.0;

/// A comment author's picture: smaller than the inbox's, to fit a line of text.
const BOX_AVATAR: f64 = 14.0;

/// An image zoomed `t` (0 to 1) of the way from `from` to filling the screen, over a darkening backdrop.
pub fn draw_zoom(ctx: &Ctx, f: &Frame, img: &HtmlImageElement, from: anim::Rect, t: f64) {
    let Some(size) = natural(img) else { return };
    ctx.set_global_alpha(0.85 * t);
    fill(ctx, 0.0, 0.0, f.size.0, f.size.1, "#000");
    ctx.set_global_alpha(1.0);
    let (x, y, w, h) = anim::zoom(from, size, f.size, t);
    let _ = ctx.draw_image_with_html_image_element_and_dw_and_dh(img, x, y, w, h);
}

/// The reviewers folded: the people on one line, the code owners on the next, each cut short to fit.
fn draw_reviewers(ctx: &Ctx, f: &Frame, entries: &[view::Entry], images: &Images, top: f64) {
    let t = f.theme;
    let right = f.size.0 - PAD;
    let mut y = top + REVIEWERS_LINE_H / 2.0;
    set_font(ctx, UI);
    let [people, owners] = view::folded_lines(entries);
    if entries.is_empty() {
        ctx.set_fill_style_str(t.muted);
        text(ctx, "Reviewers", PAD, y);
        text(ctx, "None yet", PAD + REVIEWERS_LABEL_W, y);
    }
    for (label, line) in [("Reviewers", people), ("Code owners", owners)] {
        if line.is_empty() {
            continue;
        }
        ctx.set_fill_style_str(t.muted);
        text(ctx, label, PAD, y);
        let mut x = PAD + REVIEWERS_LABEL_W;
        for entry in line {
            let (mark, _) = mark_of(t, entry.mark);
            if x + width(ctx, &format!("{mark} {}{}", entry.name, entry.note)) + entry.faces.len() as f64 * ENTRY_AVATAR_W > right {
                ctx.set_fill_style_str(t.muted);
                text(ctx, "…", x, y);
                break;
            }
            x = draw_entry(ctx, f, entry, images, x, y) + 16.0;
        }
        y += REVIEWERS_LINE_H;
    }
}

/// One reviewer or group of code owners on a line of its own, under its section's label if it's the first.
fn draw_reviewer(ctx: &Ctx, f: &Frame, entries: &[view::Entry], images: &Images, k: usize, top: f64) {
    let entry = &entries[k];
    let y = top + REVIEWERS_LINE_H / 2.0;
    set_font(ctx, UI);
    if k == 0 || entries[k - 1].owners != entry.owners {
        ctx.set_fill_style_str(f.theme.muted);
        text(ctx, if entry.owners { "Code owners" } else { "Reviewers" }, PAD, y);
    }
    draw_entry(ctx, f, entry, images, PAD + REVIEWERS_LABEL_W, y);
}

/// A line on the timeline like "(alice) alice added the label bug  2h ago", lined up with the comment boxes.
fn draw_event(ctx: &Ctx, f: &Frame, e: &Event, images: &Images, top: f64, new: bool) {
    let t = f.theme;
    let mid = top + view::EVENT_H / 2.0;
    let right = f.size.0 - PAD;
    let mut x = code_x(f.char_w) + BOX_PAD;
    let put = |ctx: &Ctx, s: &str, font: &str, color: &str, x: &mut f64| {
        set_font(ctx, font);
        *x += found_in(ctx, f, s, *x, mid, (right - *x).max(0.0), color, false);
    };
    draw_avatar(ctx, f, images.get(&e.avatar), x, mid, BOX_AVATAR);
    x += ENTRY_AVATAR_W;
    put(ctx, &e.actor, UI_BOLD, t.text, &mut x);
    put(ctx, &format!(" {}", e.action), UI, t.muted, &mut x);
    if let Some((name, avatar)) = &e.subject {
        x += 5.0;
        draw_avatar(ctx, f, images.get(avatar), x, mid, BOX_AVATAR);
        x += ENTRY_AVATAR_W;
        put(ctx, name, UI_BOLD, t.text, &mut x);
    }
    if !e.detail.is_empty() {
        put(ctx, &format!(" {}", e.detail), UI, t.text, &mut x);
    }
    if !e.at.is_empty() {
        put(ctx, &format!("  {} ago", age(&e.at)), UI, t.muted, &mut x);
    }
    if new {
        put(ctx, NEW, UI_BOLD, t.accent, &mut x);
    }
}

/// Profile pictures by URL.
type Images = HashMap<String, HtmlImageElement>;

/// Room a reviewer's picture takes before their name.
const ENTRY_AVATAR_W: f64 = BOX_AVATAR + 5.0;

/// A mark, each name with its picture, and a note, like "✓ (carol) · for o/data" or "● (o/data) or (bob) · 2 files".
/// Returns where it ends.
fn draw_entry(ctx: &Ctx, f: &Frame, entry: &view::Entry, images: &Images, x: f64, mid: f64) -> f64 {
    let t = f.theme;
    let (mark, color) = mark_of(t, entry.mark);
    let removing = entry.mark == view::Mark::Removing;
    let mark = format!("{mark} ");
    ctx.set_fill_style_str(color);
    text(ctx, &mark, x, mid);
    let mut x = x + width(ctx, &mark);
    for (k, (name, avatar)) in entry.faces.iter().enumerate() {
        if k > 0 {
            ctx.set_fill_style_str(t.muted);
            text(ctx, " or ", x, mid);
            x += width(ctx, " or ");
        }
        draw_avatar(ctx, f, images.get(avatar), x, mid, BOX_AVATAR);
        x += ENTRY_AVATAR_W;
        mark_matches(ctx, f, name, x, mid - LINE_H / 2.0, LINE_H);
        ctx.set_fill_style_str(if removing { t.muted } else { t.text });
        text(ctx, name, x, mid);
        let name_w = width(ctx, name);
        if removing {
            fill(ctx, x, mid, name_w, 1.0, t.muted);
        }
        x += name_w;
    }
    ctx.set_fill_style_str(t.muted);
    text(ctx, &entry.note, x, mid);
    x + width(ctx, &entry.note)
}

fn mark_of(t: &Theme, mark: view::Mark) -> (&'static str, &'static str) {
    match mark {
        view::Mark::Approved => ("✓", t.good),
        view::Mark::ChangesRequested => ("✕", t.bad),
        view::Mark::Waiting => ("●", t.wait),
        view::Mark::Adding => ("+", t.accent),
        view::Mark::Removing => ("−", t.muted),
    }
}

/// Room for "Code owners" before the names on its line.
pub const REVIEWERS_LABEL_W: f64 = 96.0;


/// Whether you get notifications for a PR, or the change to that waiting to be written.
pub fn subscription_label(state: Option<&str>, pending: Option<Subscription>) -> String {
    match (pending, state) {
        (Some(Subscription::Subscribed), _) => "subscribing".into(),
        (Some(Subscription::Unsubscribed), _) => "unsubscribing".into(),
        (Some(Subscription::Ignored), _) => "ignoring".into(),
        (None, Some("SUBSCRIBED")) => "subscribed".into(),
        (None, Some("UNSUBSCRIBED")) => "not subscribed".into(),
        (None, Some("IGNORED")) => "ignored".into(),
        _ => String::new(),
    }
}

/// What's waiting to be written for a notification's row, like "approve · unsubscribe".
fn pending_label(edits: &Edits, key: Option<&str>) -> String {
    let review = key.and_then(|k| edits.reviews.get(k)).map(review_label);
    let requests = key.filter(|k| edits.requests.contains_key(*k)).map(|_| "reviewers".to_string());
    let subscription = key.and_then(|k| edits.subscribe.get(k)).map(|to| to.verb().to_string());
    let transition = key.and_then(|k| edits.transitions.get(k)).map(|to| to.verb().to_string());
    let description = key.and_then(|k| edits.rewritten(k));
    [description, review, requests, subscription, transition].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// "request bob · unrequest o/data", for review requests waiting to be written.
pub fn requests_label(requests: &Requests) -> String {
    let list = |verb: &str, names: &BTreeSet<String>| (!names.is_empty()).then(|| format!("{verb} {}", names.iter().cloned().collect::<Vec<_>>().join(", ")));
    [list("request", &requests.add), list("unrequest", &requests.remove)].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// "approve · 2 comments", for a review waiting to be written.
pub fn review_label(review: &Review) -> String {
    let verdict = review.verdict.map(|v| v.label()).unwrap_or("comment");
    match review.drafts.len() {
        0 => verdict.to_string(),
        1 => format!("{verdict} · 1 comment"),
        n => format!("{verdict} · {n} comments"),
    }
}

pub fn draw_pr(ctx: &Ctx, f: &Frame, s: &PrScene) {
    let t = f.theme;
    clear(ctx, f);
    scroll_by(ctx, f, s.scroll);
    let cx = code_x(f.char_w);
    let cols = code_cols(f.size.0, f.char_w);
    let cursor_rows = s.cursor.map(|c| view::selection(s.rows, c));
    let cursor = s.cursor.map(|c| cursor_rect(f.size.0, f.char_w, s.rows, c));
    // Each comment box's lines, by its first row, worked out once per frame.
    let mut boxes: HashMap<usize, Vec<(markdown::Line, Option<&Comment>)>> = HashMap::new();
    for i in visible(s.rows, s.scroll, f.size.1) {
        set_live(live_of(&s.live, &i));
        let (top, h) = (s.rows.tops[i], s.rows.h(i));
        let row = s.rows.rows[i];
        let selected = cursor_rows.as_ref().is_some_and(|r| r.contains(&i));
        ctx.set_global_alpha(s.fade.get(i).copied().unwrap_or(1.0));
        // Diff colours first, so the selection sits on top of them.
        if let Row::Line(fi, hi, li) = row {
            match s.pr.files[fi].hunks[hi].lines[li].kind {
                Kind::Add => band(ctx, 0.0, top, f.size.0, h, t.add),
                Kind::Remove => band(ctx, 0.0, top, f.size.0, h, t.del),
                Kind::Context => {}
            }
        }
        // In object mode the cursor is a border drawn after the rows; in line mode it highlights its line.
        // The cursor's row is a shade darker than other selected rows, while the diff has the keyboard.
        let on_cursor = selected && matches!(cursor, Some(Cursor::Bar(_)));
        let highlight = match (on_cursor, s.visual.as_ref().is_some_and(|v| v.contains(&i))) {
            (true, _) if s.focused => Some(t.cursor),
            (true, _) | (_, true) => Some(t.selection),
            _ => None,
        };
        let filled = highlight.is_some();
        // A comment's lines are highlighted inside its box, where they're drawn.
        if let Some(color) = highlight.filter(|_| !matches!(row, Row::Thread(..) | Row::Note(..))) {
            band(ctx, 0.0, top, f.size.0, h, color);
        }
        match row {
            Row::Title => {
                let mid = top + 24.0;
                let meta = top + 56.0;
                set_font(ctx, UI_BOLD);
                ctx.set_fill_style_str(t.text);
                let label = [s.rewritten.clone(), s.review.map(review_label), s.transition.map(|to| to.verb().to_string())].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                ctx.set_fill_style_str(t.accent);
                right_text(ctx, &label, f.size.0 - PAD, mid);
                let label_w = if label.is_empty() { 0.0 } else { width(ctx, &label) + 16.0 };
                set_font(ctx, UI);
                let x = PAD;
                // Where the PR stands, in GitHub's colours, before its title.
                let status_w = s.pr.status.as_ref().map_or(0.0, |status| draw_status(ctx, f, status, false, x, mid) + 10.0);
                set_font(ctx, TITLE);
                draw_in(ctx, f, &s.pr.title, x + status_w, mid, f.size.0 - PAD - x - status_w - label_w, false, &|title, x| {
                    mark_matches(ctx, f, title, x, mid - 14.0, 28.0);
                    ctx.set_fill_style_str(t.text);
                    text(ctx, title, x, mid);
                });
                let shown: Vec<_> = s.pr.files.iter().filter(|f| f.mine || !s.owned_only).collect();
                let (adds, dels) = shown.iter().fold((0, 0), |(a, d), f| (a + f.additions, d + f.deletions));
                let key = format!("{} · ", s.pr.key);
                set_font(ctx, UI);
                let filters_w = draw_filters(ctx, f, s.owned_only, f.size.0 - PAD, meta);
                let subscription = subscription_label(s.pr.subscription.as_deref(), s.subscribing);
                set_font(ctx, if s.subscribing.is_some() { UI_BOLD } else { UI });
                found(ctx, f, &subscription, f.size.0 - PAD - filters_w, meta, if s.subscribing.is_some() { t.accent } else { t.muted }, true);
                let end = f.size.0 - PAD - filters_w - width(ctx, &subscription) - 16.0;
                set_font(ctx, UI);
                found(ctx, f, &key, x, meta, t.muted, false);
                let key_w = width(ctx, &key);
                draw_avatar(ctx, f, s.images.get(&avatar_of(&s.pr.author)), x + key_w, meta, BOX_AVATAR);
                // The rest, piece by piece: branches in boxes of code, and added and removed lines in their colours.
                let start = x + key_w + ENTRY_AVATAR_W;
                let mut at = start;
                // A branch has `room`, and is cut short to it.
                let mut put = |text: &str, color: &str, branch: bool, room: f64| {
                    set_font(ctx, if branch { MONO } else { UI });
                    let w = width(ctx, &fit(ctx, text, room));
                    // A branch's box has a little room around it.
                    let pad = if branch { 4.0 } else { 0.0 };
                    at += pad;
                    if branch {
                        rounded(ctx, (at - 4.0, meta - 10.0, w + 8.0, 20.0), 4.0, Some(t.surface), Some(t.border));
                    }
                    found_in(ctx, f, text, at, meta, w, color, false);
                    at += w + pad;
                };
                let author = format!("{} · ", s.pr.author);
                let stats = [(" · ".to_string(), t.muted), (format!("+{adds}"), t.good), (" ".to_string(), t.muted), (format!("−{dels}"), t.bad)];
                // The file count shares the filter's colour when it's filtered.
                let count = (format!(" · {}", files(shown.len())), if s.owned_only { t.accent } else { t.muted });
                // Long branch names are cut short to leave room for the rest: the one merged from first.
                set_font(ctx, UI);
                let rest: f64 = [author.as_str(), " → "].into_iter().chain(stats.iter().chain([&count]).map(|(text, _)| text.as_str())).map(|text| width(ctx, text)).sum();
                set_font(ctx, MONO);
                let room = (end - start - rest - 16.0).max(0.0);
                let into_room = (room - width(ctx, &s.pr.from)).max(room / 2.0);
                let from_room = room - width(ctx, &fit(ctx, &s.pr.into, into_room));
                put(&author, t.muted, false, f64::INFINITY);
                put(&s.pr.from, t.text, true, from_room);
                put(" → ", t.muted, false, f64::INFINITY);
                put(&s.pr.into, t.text, true, into_room);
                for (text, color) in stats.iter().chain([&count]) {
                    put(text, color, false, f64::INFINITY);
                }
            }
            Row::Reviewers => draw_reviewers(ctx, f, s.reviewers, s.images, top),
            Row::Reviewer(k) => draw_reviewer(ctx, f, s.reviewers, s.images, k, top),
            Row::File(fi) => {
                let file = &s.pr.files[fi];
                if !filled {
                    fill(ctx, 0.0, top, f.size.0, h, t.surface);
                }
                fill(ctx, 0.0, top, f.size.0, 1.0, t.border);
                let mid = top + h / 2.0;
                set_font(ctx, MONO_BOLD);
                draw_arrow(ctx, f, s.folds.files.contains(&fi), s.hover_arrow == Some(i), PAD, mid);
                let mut x = f.size.0 - PAD;
                set_font(ctx, MONO);
                for (label, color) in [
                    (format!("+{} −{}", file.additions, file.deletions), t.muted),
                    (file.change().to_string(), t.muted),
                    (if file.mine { "yours".to_string() } else { String::new() }, t.accent),
                    (if file.generated { "generated".to_string() } else { String::new() }, t.muted),
                    (if s.dealt.contains(&row) { "✓ viewed".to_string() } else { String::new() }, t.good),
                ] {
                    if !label.is_empty() {
                        found(ctx, f, &label, x, mid, color, true);
                        x -= width(ctx, &label) + 14.0;
                    }
                }
                set_font(ctx, FILE);
                found_in(ctx, f, &file.shown_path(), PAD + 20.0, mid, x - PAD - 24.0, if s.dealt.contains(&row) { t.muted } else { t.text }, false);
            }
            Row::NoDiff(fi) => {
                set_font(ctx, MONO);
                found_mono(ctx, f, s.pr.files[fi].no_diff(), cx, top + BOX_GAP, t.muted);
            }
            Row::Hunk(fi, hi) => {
                if !filled {
                    fill(ctx, 0.0, top, f.size.0, h, t.hunk);
                }
                set_font(ctx, MONO);
                let header = view::hunk_text(&s.pr.files[fi], hi);
                found_mono(ctx, f, &view::wrap(&header, cols + GUTTER_COLS as usize)[0], PAD, top, t.muted);
            }
            Row::Event(e) => {
                let event = &s.pr.events[e];
                draw_event(ctx, f, event, s.images, top, view::newer(&event.at, &event.actor, s.since, s.me));
            }
            // A thread under its review: a mark for whether it's resolved, where it is, and how it starts.
            Row::Raised(th) => {
                let thread = &s.pr.threads[th];
                let (mid, right) = (top + h / 2.0, f.size.0 - PAD);
                let resolved = thread.comments.first().is_some_and(|c| c.resolved);
                let (place, rest) = view::raised_text(thread);
                if s.resolving.contains(&th) {
                    fill(ctx, code_x(f.char_w) - 8.0, top + 3.0, 3.0, h - 6.0, t.wait);
                }
                let mut x = code_x(f.char_w) + BOX_PAD;
                set_font(ctx, UI_BOLD);
                ctx.set_fill_style_str(if resolved { t.good } else { t.wait });
                text(ctx, if resolved { "✓" } else { "●" }, x, mid);
                x += ENTRY_AVATAR_W;
                set_font(ctx, MONO);
                x += found_in(ctx, f, &place, x, mid, (right - x).max(0.0) * 0.5, if resolved { t.muted } else { t.text }, false) + 12.0;
                set_font(ctx, UI);
                found_in(ctx, f, &rest, x, mid, (right - x).max(0.0), t.muted, false);
            }
            Row::More(fi) => {
                if !filled {
                    fill(ctx, 0.0, top, f.size.0, h, t.hunk);
                }
                set_font(ctx, MONO);
                found_mono(ctx, f, &view::more_text(&s.pr.files[fi]), PAD, top, t.muted);
            }
            Row::Line(fi, hi, li) => {
                let line = &s.pr.files[fi].hunks[hi].lines[li];
                set_font(ctx, MONO);
                ctx.set_fill_style_str(t.muted);
                let num = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
                right_mono(ctx, &num(line.old), PAD + 5.0 * f.char_w, top);
                right_mono(ctx, &num(line.new), PAD + 10.5 * f.char_w, top);
                let sign = match line.kind {
                    Kind::Add => "+",
                    Kind::Remove => "-",
                    Kind::Context => "",
                };
                mono_line(ctx, sign, PAD + 11.0 * f.char_w, top);
                let mut at = 0;
                for (k, part) in view::wrap(&line.text, cols).iter().enumerate() {
                    // A match split across a wrap isn't highlighted.
                    for m in f.query.map(|q| view::matches(part, q)).unwrap_or_default() {
                        let chars = |s: &str| s.chars().count() as f64 * f.char_w;
                        fill(ctx, cx + chars(&part[..m.start]), top + k as f64 * LINE_H, chars(&part[m]), LINE_H, t.search);
                    }
                    draw_code(ctx, f, part, line.tokens.get(at..).unwrap_or_default(), cx, top + k as f64 * LINE_H);
                    at += part.chars().count();
                }
            }
            Row::Thread(_, l) | Row::Note(_, l) => {
                let span = view::box_rows(&s.rows.rows, i);
                let start = *span.start();
                let lines = boxes.entry(start).or_insert_with(|| {
                    let first = s.rows.rows[start];
                    view::said(view::comments(s.pr, first), box_text_w(f.size.0, f.char_w), &s.folds.open(first), s.measure)
                });
                let (line, comment) = &lines[l];
                let last = i == *span.end();
                let decision = view::comments(s.pr, row).first().and_then(|c| c.decision).filter(|_| matches!(row, Row::Note(..)));
                // Lines being edited where they are show only the box: the editor sits over them, with a bar
                // beside it.
                if let Some((_, from, to)) = s.inline.filter(|(first, from, to)| *first == s.rows.rows[start] && (*from..=*to).contains(&l)) {
                    let box_end = *span.end();
                    draw_box_line(ctx, f, s.rows, span, i, &markdown::Line::new(Vec::new(), 1.0), None, decision);
                    // The bar runs beside the editor's lines, not into the box's padding above and below them.
                    if l == from {
                        let end = (i + to - from).min(box_end);
                        let above = if i == start { BOX_TEXT_Y } else { 0.0 };
                        let below = if end == box_end { BOX_GAP + BOX_PAD } else { 0.0 };
                        fill(ctx, code_x(f.char_w) + 1.0, top + above, 3.0, s.rows.tops[end] + s.rows.h(end) - below - top - above, t.accent);
                    }
                    ctx.set_global_alpha(1.0);
                    continue;
                }
                draw_box_line(ctx, f, s.rows, span, i, line, highlight, decision);
                // An amber bar beside the box marks edits waiting to be written.
                let resolving = matches!(row, Row::Thread(t, _) if s.resolving.contains(&t));
                if resolving || view::comments(s.pr, row).iter().any(|c| c.edited) {
                    let (above, below) = (if i == start { BOX_GAP } else { 0.0 }, if last { BOX_GAP } else { 0.0 });
                    fill(ctx, code_x(f.char_w) - 8.0, top + above, 3.0, h - above - below, t.wait);
                }
                // A new line being written under this one: a bar beside where the editor sits.
                if let Some((.., editor)) = s.below.filter(|(first, under, _)| *first == s.rows.rows[start] && *under == l) {
                    let edge = if last { BOX_GAP + BOX_PAD } else { 0.0 };
                    fill(ctx, code_x(f.char_w) + 1.0, top + h - editor - edge, 3.0, editor, t.accent);
                }
                if let Some(image) = &line.image {
                    let y = if i == start { top + BOX_TEXT_Y } else { top };
                    draw_image(ctx, f, s.images.get(&image.url), code_x(f.char_w) + BOX_PAD + image.x, y, image);
                }
                // An author line gets their picture, and after their name how long ago they wrote and what's folded away.
                if let Some(c) = comment {
                    let y = if i == start { top + BOX_TEXT_Y } else { top };
                    let x = code_x(f.char_w) + BOX_PAD;
                    draw_avatar(ctx, f, s.images.get(&c.avatar), x, y + LINE_H / 2.0, BOX_AVATAR);
                    let mut after = if c.at.is_empty() { String::new() } else { format!("  {} ago", age(&c.at)) };
                    let hidden = lines.len() - 1;
                    if l == 0 && s.dealt.contains(&row) {
                        after += "  ✓ viewed";
                    }
                    if l == 0 && s.folds.boxes.contains(&s.rows.rows[start]) {
                        after += &if hidden == 1 { "  ▸ 1 more line".to_string() } else { format!("  ▸ {hidden} more lines") };
                    }
                    let name_end = x + line.spans.last().map_or(0.0, |s| s.x + s.w);
                    set_font(ctx, UI);
                    ctx.set_fill_style_str(t.muted);
                    mono_line(ctx, &after, name_end, y);
                    if view::newer(&c.at, c.login(), s.since, s.me) {
                        let x = name_end + width(ctx, &after);
                        set_font(ctx, UI_BOLD);
                        ctx.set_fill_style_str(t.accent);
                        mono_line(ctx, NEW, x, y);
                    }
                }
            }
            Row::Outdated(_) => {
                set_font(ctx, MONO);
                found_mono(ctx, f, "Outdated comments", cx, top + BOX_GAP, t.muted);
            }
            // An empty box that waits for your comment.
            Row::Compose => {
                let cx = code_x(f.char_w);
                rounded(ctx, (cx, top + BOX_GAP, f.size.0 - cx - PAD, h - 2.0 * BOX_GAP), 6.0, Some(t.bg), Some(t.border));
                set_font(ctx, UI);
                found(ctx, f, COMPOSE, cx + BOX_PAD, top + h / 2.0, t.muted, false);
            }
            Row::Verdict => {
                let review = s.review.expect("a verdict comes from the review");
                let cx = code_x(f.char_w);
                let verdict = review.verdict.map(|v| v.label()).unwrap_or_default();
                let decision = match review.verdict {
                    Some(Verdict::Approve) => Some(Decision::Approved),
                    Some(Verdict::RequestChanges) => Some(Decision::ChangesRequested),
                    _ => None,
                };
                let r = (cx, top + BOX_GAP, f.size.0 - cx - PAD, h - 2.0 * BOX_GAP);
                rounded(ctx, r, 6.0, Some(decision_tint(t, decision)), Some(t.accent));
                fill(ctx, cx - 8.0, r.1, 3.0, r.3, t.wait);
                if let Some(d) = decision {
                    draw_decision(ctx, f, d, f.size.0 - PAD - BOX_PAD - DECISION / 2.0, top + BOX_TEXT_Y + LINE_H / 2.0);
                }
                set_font(ctx, MONO_BOLD);
                ctx.set_fill_style_str(t.accent);
                mono_line(ctx, &format!("Your review · {verdict}"), cx + BOX_PAD, top + BOX_TEXT_Y);
                set_font(ctx, MONO);
                ctx.set_fill_style_str(t.text);
                if !review.body.is_empty() {
                    for (k, part) in view::wrap(&review.body, cols - view::BOX_INSET_COLS).iter().enumerate() {
                        mono_line(ctx, part, cx + BOX_PAD, top + BOX_TEXT_Y + (k + 1) as f64 * LINE_H);
                    }
                }
            }
            Row::Draft(d) => {
                let draft = &s.review.expect("drafts come from the review").drafts[d];
                draw_draft_box(ctx, f, draft, top, h, false);
                fill(ctx, cx - 8.0, top + BOX_GAP, 3.0, h - 2.0 * BOX_GAP, t.wait);
                set_font(ctx, MONO);
                ctx.set_fill_style_str(t.text);
                for (k, part) in view::wrap(&draft.body, cols - view::BOX_INSET_COLS).iter().enumerate() {
                    mono_line(ctx, part, cx + BOX_PAD, top + BOX_TEXT_Y + (k + 1) as f64 * LINE_H);
                }
            }
            Row::Editor => {
                match s.editing {
                    Some(Some(draft)) => draw_draft_box(ctx, f, draft, top, h, true),
                    Some(None) => {
                        let cx = code_x(f.char_w);
                        rounded(ctx, (cx, top + BOX_GAP, f.size.0 - cx - PAD, h - 2.0 * BOX_GAP), 6.0, Some(t.selection), Some(t.accent));
                        set_font(ctx, MONO_BOLD);
                        ctx.set_fill_style_str(t.accent);
                        let verdict = s.review.and_then(|r| r.verdict).map_or("comment", |v| v.label());
                        mono_line(ctx, &format!("Your review · {verdict}"), cx + BOX_PAD, top + BOX_TEXT_Y);
                    }
                    None => {}
                }
            }
        }
        ctx.set_global_alpha(1.0);
    }
    if let Some((i, [x, y, w, h])) = s.hover.filter(|(i, _)| *i < s.rows.rows.len()) {
        fill(ctx, x, s.rows.tops[i] + y, w, h, HOVER);
    }
    match cursor.filter(|_| s.focused) {
        Some(Cursor::Bar(r)) => fill(ctx, r.0, r.1, r.2, r.3, t.accent),
        Some(Cursor::Border(r)) => {
            rounded(ctx, (r.0 + 0.5, r.1 + 0.5, r.2 - 1.0, r.3 - 1.0), 6.0, None, None);
            ctx.set_stroke_style_str(t.accent);
            ctx.set_line_width(2.0);
            ctx.stroke();
        }
        None => {}
    }
    set_live(None);
    let _ = ctx.set_transform(f.dpr, 0.0, 0.0, f.dpr, f.dpr * f.left, 0.0);
}

/// One line of a comment box: its slice of the box's background, then its text.
/// A review's decision shows as a badge at the box's top right, and colours its border.
#[allow(clippy::too_many_arguments)]
fn draw_box_line(
    ctx: &Ctx,
    f: &Frame,
    rows: &Rows<Row>,
    span: RangeInclusive<usize>,
    i: usize,
    line: &markdown::Line,
    highlight: Option<&str>,
    decision: Option<Decision>,
) {
    let t = f.theme;
    let cx = code_x(f.char_w);
    let (top, h) = (rows.tops[i], rows.h(i));
    let box_top = rows.tops[*span.start()];
    let box_bottom = rows.tops[*span.end()] + rows.h(*span.end());
    ctx.save();
    ctx.begin_path();
    // Each row draws its slice of the box, reaching a hair into the row below: slices that meet between
    // screen pixels would otherwise show a thin line across the box.
    ctx.rect(0.0, top, f.size.0, h + 0.5);
    ctx.clip();
    let r = (cx, box_top + BOX_GAP, f.size.0 - PAD - cx, box_bottom - box_top - 2.0 * BOX_GAP);
    rounded(ctx, r, 6.0, Some(decision_tint(t, decision)), Some(decision.map_or(t.border, |d| decision_color(t, d))));
    ctx.restore();
    let y = if i == *span.start() { top + BOX_TEXT_Y } else { top };
    if let Some(d) = decision.filter(|_| i == *span.start()) {
        draw_decision(ctx, f, d, f.size.0 - PAD - BOX_PAD - DECISION / 2.0, y + LINE_H / 2.0);
    }
    if let Some(color) = highlight {
        band(ctx, cx + 1.0, y, f.size.0 - PAD - cx - 2.0, line.height(), color);
    }
    // The cursor's bar is as tall as the line, not the row, which also holds the box's padding.
    if highlight == Some(t.cursor) {
        band(ctx, cx + 1.0, y, 3.0, line.height(), t.accent);
    }
    draw_line(ctx, f, line, cx + BOX_PAD, y);
}

/// How big a review's decision badge is.
const DECISION: f64 = 20.0;

/// A box's background: green for an approval and red for changes requested, like added and removed lines.
fn decision_tint(t: &Theme, d: Option<Decision>) -> &'static str {
    match d {
        Some(Decision::Approved) => t.add,
        Some(Decision::ChangesRequested) => t.del,
        _ => t.surface,
    }
}

fn decision_color(t: &Theme, d: Decision) -> &'static str {
    match d {
        Decision::Approved => t.good,
        Decision::ChangesRequested => t.bad,
        Decision::Dismissed => t.muted,
    }
}

/// A round badge centred on (`cx`, `cy`): a check for approved, a cross for changes requested, a dash for dismissed.
fn draw_decision(ctx: &Ctx, f: &Frame, d: Decision, cx: f64, cy: f64) {
    let r = DECISION / 2.0;
    ctx.set_fill_style_str(decision_color(f.theme, d));
    ctx.begin_path();
    let _ = ctx.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
    ctx.fill();
    // Each mark as points on a grid where the badge spans -1 to 1.
    let strokes: &[&[(f64, f64)]] = match d {
        Decision::Approved => &[&[(-0.45, 0.0), (-0.12, 0.33), (0.45, -0.3)]],
        Decision::ChangesRequested => &[&[(-0.35, -0.35), (0.35, 0.35)], &[(0.35, -0.35), (-0.35, 0.35)]],
        Decision::Dismissed => &[&[(-0.4, 0.0), (0.4, 0.0)]],
    };
    ctx.set_stroke_style_str(f.theme.on_fill);
    ctx.set_line_width(2.0);
    ctx.set_line_cap("round");
    ctx.set_line_join("round");
    ctx.begin_path();
    for points in strokes {
        for (k, (x, y)) in points.iter().enumerate() {
            let (x, y) = (cx + x * r, cy + y * r);
            if k == 0 { ctx.move_to(x, y) } else { ctx.line_to(x, y) }
        }
    }
    ctx.stroke();
    ctx.set_line_cap("butt");
}

/// The box and label of a draft comment. The editor's textarea sits inside it, under the label.
fn draw_draft_box(ctx: &Ctx, f: &Frame, draft: &Draft, top: f64, h: f64, editing: bool) {
    let t = f.theme;
    let cx = code_x(f.char_w);
    let r = (cx, top + BOX_GAP, f.size.0 - cx - PAD, h - 2.0 * BOX_GAP);
    rounded(ctx, r, 6.0, Some(if editing { t.selection } else { t.surface }), Some(t.accent));
    set_font(ctx, MONO_BOLD);
    ctx.set_fill_style_str(t.accent);
    mono_line(ctx, &draft_label(draft), cx + BOX_PAD, top + BOX_TEXT_Y);
}

/// "Draft · lines 3–5", at the top of a draft's box.
pub fn draft_label(draft: &Draft) -> String {
    match draft.start {
        Some((_, start)) => format!("Draft · lines {start}–{}", draft.line),
        None => format!("Draft · line {}", draft.line),
    }
}

/// Marks what's new since you last looked.
const NEW: &str = "  ● new";

/// An empty screen, for while something loads.
/// How wide the file tree is until it's dragged wider or narrower, and the narrowest it goes.
pub const TREE_W: f64 = 240.0;
pub const TREE_MIN_W: f64 = 160.0;
/// Room above the tree's first row, for its heading.
pub const TREE_TOP: f64 = 44.0;
pub const TREE_ROW_H: f64 = 24.0;

pub struct TreeScene<'a> {
    /// How wide the tree is.
    pub w: f64,
    pub nodes: &'a [tree::Node],
    pub files: &'a [File],
    /// The file the diff's cursor is in.
    pub current: Option<usize>,
    /// The tree's cursor, when it has the keyboard.
    pub cursor: Option<usize>,
    /// The rows selected with it, if any.
    pub selected: Option<RangeInclusive<usize>>,
    /// The folder under the mouse, which a click folds.
    pub hover: Option<usize>,
    /// The nodes that are live, the cursor's and the one under the mouse, each with for how long: a name
    /// too long for the tree goes round.
    pub live: Vec<(usize, f64)>,
    pub collapsed: &'a BTreeSet<String>,
    pub scroll: f64,
    /// How many files the tree has, collapsed folders' too.
    pub count: usize,
    /// The files you've dealt with, each by its row in the diff.
    pub dealt: &'a BTreeSet<Row>,
}

/// The file tree down the left of the canvas.
pub fn draw_tree(ctx: &Ctx, f: &Frame, s: &TreeScene) {
    let tree_w = s.w;
    let t = f.theme;
    let _ = ctx.set_transform(f.dpr, 0.0, 0.0, f.dpr, 0.0, 0.0);
    fill(ctx, 0.0, 0.0, tree_w, f.size.1, t.surface);
    fill(ctx, tree_w - 1.0, 0.0, 1.0, f.size.1, t.border);
    ctx.save();
    ctx.begin_path();
    ctx.rect(0.0, TREE_TOP, tree_w - 1.0, f.size.1 - TREE_TOP);
    ctx.clip();
    for (i, node) in s.nodes.iter().enumerate() {
        let top = TREE_TOP + i as f64 * TREE_ROW_H - (s.scroll * f.dpr).round() / f.dpr;
        if top + TREE_ROW_H < TREE_TOP || top > f.size.1 {
            continue;
        }
        let mid = top + TREE_ROW_H / 2.0;
        // A moved file lights up in both places: where it is and where it was.
        let current = matches!(node, tree::Node::File { file, .. } if Some(*file) == s.current);
        if s.cursor == Some(i) {
            band(ctx, 0.0, top, tree_w - 1.0, TREE_ROW_H, t.cursor);
        } else if current || s.selected.as_ref().is_some_and(|rows| rows.contains(&i)) {
            band(ctx, 0.0, top, tree_w - 1.0, TREE_ROW_H, t.selection);
        }
        if s.cursor == Some(i) {
            fill(ctx, 0.0, top, 3.0, TREE_ROW_H, t.accent);
        }
        if s.hover == Some(i) {
            fill(ctx, 0.0, top, tree_w - 1.0, TREE_ROW_H, HOVER);
        }
        let x = PAD + node.depth() as f64 * 14.0;
        set_font(ctx, UI);
        set_live(live_of(&s.live, &i));
        match node {
            tree::Node::Dir { path, name, .. } => {
                ctx.set_fill_style_str(t.muted);
                text(ctx, if s.collapsed.contains(path) { "▸" } else { "▾" }, x, mid);
                text_in(ctx, f, &format!("{name}/"), x + 14.0, mid, tree_w - PAD - x - 14.0);
            }
            // Where a moved file used to be: crossed out, pointing on to where it went.
            tree::Node::File { name, was: true, .. } => {
                let x = x + 14.0;
                let name_w = found_in(ctx, f, name, x, mid, tree_w - PAD - x - 20.0, t.muted, false);
                fill(ctx, x, mid, name_w, 1.0, t.muted);
                text(ctx, "→", x + name_w + 6.0, mid);
            }
            tree::Node::File { file: index, name, .. } => {
                let file = &s.files[*index];
                let stats = format!("+{} −{}", view::short(file.additions), view::short(file.deletions));
                ctx.set_fill_style_str(t.muted);
                right_text(ctx, &stats, tree_w - PAD, mid);
                let stats_w = width(ctx, &stats) + 10.0;
                let x = x + 14.0;
                // A moved file points back to where it came from.
                let came = if file.from.is_some() { 20.0 } else { 0.0 };
                let color = match file.status.as_str() {
                    _ if s.dealt.contains(&Row::File(*index)) || file.generated => t.muted,
                    "added" => t.good,
                    "removed" => t.bad,
                    _ => t.text,
                };
                let name_w = found_in(ctx, f, name, x, mid, tree_w - PAD - stats_w - x - came, color, false);
                if file.from.is_some() {
                    ctx.set_fill_style_str(t.muted);
                    text(ctx, "←", x + name_w + 6.0, mid);
                }
                if file.mine {
                    ctx.set_fill_style_str(t.accent);
                    ctx.begin_path();
                    let _ = ctx.arc(x - 7.0, mid, 2.5, 0.0, std::f64::consts::TAU);
                    ctx.fill();
                }
            }
        }
    }
    set_live(None);
    ctx.restore();
    fill(ctx, 0.0, 0.0, tree_w - 1.0, TREE_TOP, t.surface);
    set_font(ctx, UI_BOLD);
    ctx.set_fill_style_str(t.muted);
    text(ctx, &format!("Files · {}", s.count), PAD, 22.0);
}

/// A PR that's still loading: bars where its title, comments and diff will be. Its `title` shows if the
/// inbox knows it.
pub fn draw_pr_skeleton(ctx: &Ctx, f: &Frame, title: Option<&str>, now: f64) {
    let t = f.theme;
    clear(ctx, f);
    let (cx, w) = (code_x(f.char_w), f.size.0);
    let wide = w - PAD - cx;
    let mut bars = vec![(PAD, 50.0, 420.0_f64.min(wide), 12.0)];
    match title {
        Some(title) => {
            set_font(ctx, TITLE);
            ctx.set_fill_style_str(t.text);
            text_in(ctx, f, title, PAD, 24.0, w - 2.0 * PAD);
        }
        None => bars.push((PAD, 13.0, 360.0_f64.min(wide), 22.0)),
    }
    // Two comments, then two files of a few lines each.
    for y in [96.0, 206.0] {
        rounded(ctx, (cx, y, wide, 92.0), 6.0, None, Some(t.border));
        bars.extend([(cx + 12.0, y + 12.0, 16.0, 16.0), (cx + 36.0, y + 14.0, 120.0, 12.0), (cx + 12.0, y + 42.0, wide * 0.7, 12.0), (cx + 12.0, y + 64.0, wide * 0.45, 12.0)]);
    }
    for y in [326.0, 516.0] {
        fill(ctx, 0.0, y, w, 1.0, t.border);
        bars.push((PAD + 20.0, y + 12.0, 280.0_f64.min(wide), 12.0));
        let lines = [0.5, 0.35, 0.6, 0.25, 0.45, 0.3];
        bars.extend(lines.iter().enumerate().map(|(i, part)| (cx, y + 46.0 + i as f64 * 20.0, wide * part, 10.0)));
    }
    shimmer(ctx, f, now, &bars);
}

/// The file tree of a PR that's still loading.
pub fn draw_tree_skeleton(ctx: &Ctx, f: &Frame, tree_w: f64, now: f64) {
    let t = f.theme;
    let _ = ctx.set_transform(f.dpr, 0.0, 0.0, f.dpr, 0.0, 0.0);
    fill(ctx, 0.0, 0.0, tree_w, f.size.1, t.surface);
    fill(ctx, tree_w - 1.0, 0.0, 1.0, f.size.1, t.border);
    let rows = [(0.0, 60.0), (1.0, 110.0), (1.0, 80.0), (0.0, 50.0), (1.0, 70.0), (2.0, 120.0), (2.0, 90.0), (0.0, 100.0)];
    let bars: Vec<_> = rows.iter().enumerate().map(|(i, (depth, w))| (PAD + depth * 14.0, TREE_TOP + i as f64 * TREE_ROW_H + 7.0, *w, 10.0)).collect();
    shimmer(ctx, f, now, &bars);
}

/// An inbox that's loading for the first time: each section's heading, over bars where its rows will be.
pub fn draw_inbox_skeleton(ctx: &Ctx, f: &Frame, sections: &[&str], now: f64) {
    let t = f.theme;
    clear(ctx, f);
    let mut bars = Vec::new();
    for (s, title) in sections.iter().enumerate() {
        let top = view::TOP_H + s as f64 * (view::GROUP_H + 3.0 * view::ITEM_H);
        set_font(ctx, HEADING);
        ctx.set_fill_style_str(t.text);
        text(ctx, title, PAD + 16.0, top + view::GROUP_H - 14.0);
        for (row, part) in [0.3, 0.2, 0.26].iter().enumerate() {
            let mid = top + view::GROUP_H + (row as f64 + 0.5) * view::ITEM_H;
            bars.extend([(PAD + 14.0, mid - 5.0, 60.0, 10.0), (170.0, mid - 8.0, 16.0, 16.0), (194.0, mid - 5.0, 50.0, 10.0)]);
            bars.extend([(297.0, mid - 5.0, f.size.0 * part, 10.0), (f.size.0 - PAD - 40.0, mid - 5.0, 40.0, 10.0)]);
        }
    }
    shimmer(ctx, f, now, &bars);
}
