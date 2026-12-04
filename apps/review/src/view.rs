//! What's on screen, as rows: the inbox's groups and notifications, and a PR's files, diff lines and comments.
//! Pure: row heights come from character counts, since PR text is drawn in a monospace font.

use modeline::markdown;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::RangeInclusive;

use crate::diff::Side;
use crate::commands::Action;
use crate::model::{avatar_of, Comment, Draft, Notification, Pr, Requests, Shelf, Summary};
use crate::owners::Need;
use crate::rc::{Section, Source};

pub use modeline::rows::{expand, find, matches, search, short, wrap, Rows, BOX_GAP, BOX_PAD, LINE_H};

/// Space above the inbox's first row, for its title bar.
pub const TOP_H: f64 = 12.0;
pub use modeline::tabs::TABS_H;
pub const GROUP_H: f64 = 48.0;
/// A heading for a group of notifications, inside their section.
pub const SUBGROUP_H: f64 = 32.0;
pub const ITEM_H: f64 = 30.0;
/// The room under an open heading with nothing in it, for a line that says so.
pub const EMPTY_H: f64 = 28.0;
pub const TITLE_H: f64 = 80.0;
/// A line of who's reviewing, under the title.
pub const REVIEWERS_LINE_H: f64 = 22.0;
pub const FILE_H: f64 = 34.0;
/// A line on the timeline for an event, like a commit.
pub const EVENT_H: f64 = 24.0;
/// Columns a comment box's text gives up to its padding.
pub const BOX_INSET_COLS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InboxRow {
    /// A group's heading, by its index in the titles `inbox` returns.
    Group(usize),
    /// Index into the notifications.
    Item(usize),
}

/// How the notifications section splits up: why you got them.
const GROUPS: &[(&str, &[&str])] = &[
    ("Review requested", &["review_requested"]),
    ("Mentioned", &["mention", "team_mention"]),
    ("Your PRs", &["author"]),
    ("Assigned", &["assign"]),
    ("Commented", &["comment"]),
];

/// What the line for a thread under its review says: where it is, then how its first comment starts and how
/// many replies it has.
pub fn raised_text(thread: &crate::model::Thread) -> (String, String) {
    let place = thread.line.map_or(format!("{} (outdated)", thread.path), |line| format!("{}:{line}", thread.path));
    let first = thread.comments.first().and_then(|c| c.body.lines().find(|line| !line.trim().is_empty())).unwrap_or_default();
    let replies = match thread.comments.len().saturating_sub(1) {
        0 => String::new(),
        1 => " · 1 reply".to_string(),
        n => format!(" · {n} replies"),
    };
    (place, format!("{}{replies}", first.trim()))
}

/// A group's heading: its title, and how many rows it holds, shown or folded away.
#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    pub title: String,
    pub count: usize,
    /// 0 for a section, 1 for a group of notifications inside one.
    pub depth: usize,
    /// Where a section's rows come from, like "is:pr author:@me".
    pub source: String,
}

/// Splits a search like "is:pr author:@me" into pieces, each with whether it is a qualifier's value.
/// A value is what follows the first colon of a word; the rest, spaces included, is not.
pub fn qualifier_pieces(search: &str) -> Vec<(&str, bool)> {
    search
        .split_inclusive(' ')
        .flat_map(|word| match word.find(':') {
            Some(colon) => vec![(&word[..=colon], false), (&word[colon + 1..], true)],
            None => vec![(word, false)],
        })
        .filter(|(piece, _)| !piece.is_empty())
        .collect()
}

/// A section's rows, under a heading for each group, or none.
type Groups<'a> = Vec<(Option<&'a str>, Vec<usize>)>;

/// The inbox's rows, section by section, and each heading. A PR shows in every section that has it, unless
/// it's `hidden`: then it shows in none. A search section lists the PRs it found: first those in no folder, then each of its `shelves` folders, in the order you gave them.
/// PRs you haven't placed come first, newest first. The notifications section lists your notifications under
/// a heading for each reason you got them, newest first. With `show_hidden`, a last section lists the hidden
/// PRs. With `only`, the sections are tabs: just that one's rows show, under the strip of tabs and with no
/// heading of its own, since its tab says what a heading would. The headings returned are the same either
/// way.
pub fn inbox<'a>(
    sections: &[Section],
    notifications: &[Notification],
    folded: &BTreeSet<String>,
    hidden: &BTreeSet<String>,
    show_hidden: bool,
    shelves: &'a BTreeMap<String, Shelf>,
    only: Option<usize>,
) -> (Rows<InboxRow>, Vec<Heading>) {
    let is_hidden = |n: &Notification| n.key().is_some_and(|k| hidden.contains(&k));
    let group_of = |n: &Notification| GROUPS.iter().position(|(_, reasons)| reasons.contains(&n.reason.as_str())).unwrap_or(GROUPS.len());
    let key = |i: usize| notifications[i].key().unwrap_or_else(|| notifications[i].id.clone());
    let newest_first = |a: &usize, b: &usize| notifications[*b].updated_at.cmp(&notifications[*a].updated_at);
    let mut all: Vec<(String, String, Groups<'a>)> = Vec::new();
    for (s, section) in sections.iter().enumerate() {
        let groups: Groups = match &section.source {
            Source::Search(_) => {
                let found: Vec<usize> =
                    (0..notifications.len()).filter(|&i| notifications[i].section == Some(s) && !is_hidden(&notifications[i])).collect();
                let shelf = shelves.get(&section.title);
                let folders = shelf.map_or(&[][..], |shelf| &shelf.folders);
                let placed = |i: &usize| shelf.and_then(|shelf| shelf.loose.iter().position(|k| *k == key(*i)));
                let mut loose: Vec<usize> = found.iter().copied().filter(|&i| !folders.iter().any(|f| f.prs.contains(&key(i)))).collect();
                loose.sort_by(|a, b| placed(a).cmp(&placed(b)).then(newest_first(a, b)));
                let folders = folders.iter().map(|f| (Some(f.name.as_str()), f.prs.iter().filter_map(|k| found.iter().copied().find(|&i| key(i) == *k)).collect()));
                Some((None, loose)).into_iter().filter(|(_, loose)| !loose.is_empty()).chain(folders).collect()
            }
            Source::Notifications => (0..=GROUPS.len())
                .map(|g| {
                    let mut items: Vec<usize> =
                        (0..notifications.len()).filter(|&i| notifications[i].is_notification() && group_of(&notifications[i]) == g && !is_hidden(&notifications[i])).collect();
                    items.sort_by(newest_first);
                    (Some(GROUPS.get(g).map_or("Other", |(name, _)| *name)), items)
                })
                .filter(|(_, items)| !items.is_empty())
                .collect(),
        };
        let source = match &section.source {
            Source::Search(query) => query.clone(),
            Source::Notifications => "GitHub notifications".into(),
        };
        all.push((section.title.clone(), source, groups));
    }
    if show_hidden {
        // Each shows once: as a search found it, if one did.
        let mut seen = HashSet::new();
        let mut items: Vec<usize> = (0..notifications.len()).filter(|&i| is_hidden(&notifications[i])).collect();
        items.sort_by_key(|&i| notifications[i].is_notification());
        items.retain(|&i| seen.insert(key(i)));
        items.sort_by(newest_first);
        all.push(("Hidden".into(), "hidden in this app".into(), Some((None, items)).into_iter().filter(|(_, items)| !items.is_empty()).collect()));
    }
    let mut rows = Rows::new(TOP_H + if only.is_some() { TABS_H } else { 0.0 });
    let mut titles = Vec::new();
    // A section with nothing in it still shows its heading.
    for (s, (section, source, groups)) in all.into_iter().enumerate() {
        let count = groups.iter().map(|(_, items)| items.len()).sum();
        // As tabs, one section shows, always open, and the others keep their headings, for their counts.
        let shows = only.is_none_or(|only| only == s);
        let open = only.is_some() || !folded.contains(&section);
        let room = |empty: bool| if empty { EMPTY_H } else { 0.0 };
        if only.is_none() {
            rows.push(InboxRow::Group(titles.len()), GROUP_H + room(open && groups.is_empty()));
        }
        titles.push(Heading { title: section, count, depth: 0, source });
        for (title, items) in groups {
            let mut open = open;
            if let Some(title) = title {
                let shown = open && shows;
                open &= !folded.contains(title);
                if shown {
                    rows.push(InboxRow::Group(titles.len()), SUBGROUP_H + room(open && items.is_empty()));
                }
                titles.push(Heading { title: title.to_string(), count: items.len(), depth: 1, source: String::new() });
            }
            if open && shows {
                for i in items {
                    rows.push(InboxRow::Item(i), ITEM_H);
                }
            }
        }
    }
    (rows, titles)
}

/// The sections' headings among `titles`, in order: one for each tab, when the sections are tabs.
pub fn sections(titles: &[Heading]) -> Vec<usize> {
    (0..titles.len()).filter(|&g| titles[g].depth == 0).collect()
}

/// The headings row `i` is under, innermost first: its group's, then its section's. As tabs, the rows have
/// no section heading among them: `top` is the showing section's.
pub fn headings_over(rows: &[InboxRow], titles: &[Heading], i: usize, top: Option<usize>) -> Vec<usize> {
    let mut depth = match rows[i] {
        InboxRow::Group(g) => titles[g].depth,
        InboxRow::Item(_) => usize::MAX,
    };
    let mut over = Vec::new();
    for row in rows[..i].iter().rev() {
        if let InboxRow::Group(g) = *row {
            if titles[g].depth < depth {
                depth = titles[g].depth;
                over.push(g);
            }
        }
    }
    over.extend(top);
    over
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Row {
    Title,
    /// Who's been asked to review, who has, and which code owners have to approve, folded to a line each.
    Reviewers,
    /// Unfolded, one of those reviewers or code owner groups.
    Reviewer(usize),
    /// Your review's verdict and message, waiting to be written.
    Verdict,
    /// An empty box after the conversation, where a comment of yours starts.
    Compose,
    File(usize),
    /// A file with no diff to show: binary, or too big for GitHub to send.
    NoDiff(usize),
    Hunk(usize, usize),
    /// File, hunk and line.
    Line(usize, usize, usize),
    /// A thread on a line, and a line of its box: author lines and body lines, top to bottom.
    Thread(usize, usize),
    /// A comment in the PR's conversation, not on a line, and a line of its box.
    Note(usize, usize),
    /// Something else on the PR's timeline, like a commit or a label.
    Event(usize),
    /// A thread on the code, listed under the review that raised it.
    Raised(usize),
    /// After a file's last hunk, where more of the file below it can be shown.
    More(usize),
    /// The heading above a file's comments that no longer match a line.
    Outdated(usize),
    Draft(usize),
    /// Where the comment editor sits.
    Editor,
}

/// What a fold command does to each fold it touches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FoldTo {
    Toggle,
    Open,
    Close,
}

/// What's folded in a PR.
#[derive(Clone, Debug, Default)]
pub struct Folds {
    /// Files showing only their header.
    pub files: BTreeSet<usize>,
    /// Comment boxes showing only their first line, each by its first row.
    pub boxes: BTreeSet<Row>,
    /// Comment boxes whose <details> are open, each by its first row.
    pub details: BTreeSet<Row>,
    /// Each <details> that's the other way than the rest of its box: by the box's first row, which of the
    /// box's comments it's in, and which of that comment's <details> it is.
    pub flipped: BTreeSet<(Row, usize, usize)>,
    /// Whether the reviewers show one to a line.
    pub reviewers: bool,
    /// Whether the timeline shows events besides comments and reviews.
    pub activity: bool,
}

impl Folds {
    /// Nothing folded, and every <details> open: everything search can find.
    pub fn none(pr: &Pr) -> Folds {
        let threads = (0..pr.threads.len()).map(|t| Row::Thread(t, 0));
        let notes = (0..pr.conversation.len()).map(|n| Row::Note(n, 0));
        Folds { details: threads.chain(notes).collect(), reviewers: true, activity: true, ..Folds::default() }
    }

    /// Whether a <details> shows what's inside it, in the box that starts at row `first`: by which of the
    /// box's comments it's in, and which of that comment's <details> it is.
    pub fn open(&self, first: Row) -> impl Fn(usize, usize) -> bool + '_ {
        move |comment, nth| self.details.contains(&first) != self.flipped.contains(&(first, comment, nth))
    }

    /// Folds what the rows in `targets` belong to. In object mode that's files and comment boxes;
    /// in line mode it's the <details> in comment boxes.
    pub fn apply(&mut self, rows: &[Row], targets: RangeInclusive<usize>, object_mode: bool, to: FoldTo) {
        // Each set holds what's in one state, so closing adds to `files` and `boxes` but takes from `details`.
        // `add` None toggles.
        fn set<T: Ord>(set: &mut BTreeSet<T>, item: T, add: Option<bool>) {
            if add.unwrap_or(!set.contains(&item)) {
                set.insert(item);
            } else {
                set.remove(&item);
            }
        }
        let close = match to {
            FoldTo::Toggle => None,
            FoldTo::Open => Some(false),
            FoldTo::Close => Some(true),
        };
        if object_mode && targets.clone().any(|i| matches!(rows[i], Row::Reviewers | Row::Reviewer(_))) {
            self.reviewers = !close.unwrap_or(self.reviewers);
        }
        for i in targets {
            let first = rows[*box_rows(rows, i).start()];
            match (rows[i], object_mode) {
                (Row::File(f), true) => set(&mut self.files, f, close),
                (Row::Thread(..) | Row::Note(..), true) => set(&mut self.boxes, first, close),
                // All of a box's <details> go one way, whichever way each was.
                (Row::Thread(..) | Row::Note(..), false) => {
                    set(&mut self.details, first, close.map(|c| !c));
                    self.flipped.retain(|(row, ..)| *row != first);
                }
                _ => {}
            }
        }
    }
}

/// A draft being written: where it goes (None for your review's message), which draft it replaces, and how many
/// lines the editor holds.
pub struct Slot<'a> {
    pub draft: Option<&'a Draft>,
    pub replaces: Option<usize>,
    pub lines: usize,
    /// The lines of a comment the editor stands in for while they're edited in place: the box's first row,
    /// and the first and last of its lines.
    pub inline: Option<(Row, usize, usize)>,
    /// A comment's line the editor sits under, for a new line there: the box's first row, and the line.
    pub below: Option<(Row, usize)>,
}

/// How much room text has: code in monospace columns, comments in pixels.
pub struct Fit<'a> {
    /// How many characters of code fit beside the line numbers.
    pub cols: usize,
    /// How wide a comment's text can be.
    pub text_w: f64,
    pub measure: markdown::Measure<'a>,
}

/// `verdict` is your review's message, when you've picked a verdict. With `owned_only`, files you don't own are left out.
/// `reviewers` show under the title: None leaves them out.
#[allow(clippy::too_many_arguments)]
pub fn pr(pr: &Pr, drafts: &[Draft], verdict: Option<&str>, folds: &Folds, slot: Option<&Slot>, fit: &Fit, owned_only: bool, reviewers: Option<&[Entry]>) -> Rows<Row> {
    let mut rows = Rows::new(0.0);
    rows.push(Row::Title, TITLE_H);
    // Once they're known, the reviewers have a row even when there are none, as somewhere to ask for one.
    let known = reviewers.is_some();
    let reviewers = reviewers.unwrap_or_default();
    if known && reviewers.is_empty() {
        rows.push(Row::Reviewers, REVIEWERS_LINE_H + BOX_GAP);
    } else if folds.reviewers {
        for k in 0..reviewers.len() {
            rows.push(Row::Reviewer(k), REVIEWERS_LINE_H + if k == reviewers.len() - 1 { BOX_GAP } else { 0.0 });
        }
    } else if !reviewers.is_empty() {
        let lines = folded_lines(reviewers).iter().filter(|l| !l.is_empty()).count();
        rows.push(Row::Reviewers, lines as f64 * REVIEWERS_LINE_H + BOX_GAP);
    }
    let cols = fit.cols;
    let box_cols = cols.saturating_sub(BOX_INSET_COLS);
    let editor_h = slot.map_or(0.0, |s| box_h(1 + s.lines.max(1)));
    // A box takes one row per line, and its first and last rows hold its padding.
    let push_box = |rows: &mut Rows<Row>, row: &dyn Fn(usize) -> Row, comments: &[Comment]| {
        let mut lines = said(comments, fit.text_w, &folds.open(row(0)), fit.measure);
        if folds.boxes.contains(&row(0)) {
            lines.truncate(1);
        }
        let n = lines.len();
        let edited = slot.and_then(|s| s.inline).filter(|(first, ..)| *first == row(0));
        // Room under a line for the editor, when it holds a new line.
        let under = slot.and_then(|s| s.below).filter(|(first, _)| *first == row(0)).map(|(_, l)| l);
        let editor = slot.map_or(1, |s| s.lines.max(1)) as f64 * LINE_H;
        // The unit being built: where it was written, and its first row.
        let mut unit: Option<((usize, usize), usize)> = None;
        for (l, (line, by)) in lines.iter().enumerate() {
            let edge = BOX_GAP + BOX_PAD;
            let edges = if l == 0 { edge } else { 0.0 } + if l == n - 1 { edge } else { 0.0 };
            let at = rows.rows.len();
            match edited {
                // The lines being edited make room for the editor: the first is as tall as it, and the rest
                // take no room. They stay rows of the box, so the box holds together.
                Some((_, from, to)) if l == from => {
                    let below = if to == n - 1 { edge } else { 0.0 };
                    rows.push_in(row(l), editor + below, Some(at));
                }
                Some((_, from, to)) if (from..=to).contains(&l) => rows.push_in(row(l), 0.0, Some(at - (l - from))),
                _ => {
                    // An author's line stands for the whole comment. Below it, lines written together share
                    // a unit, and the blank lines between blocks have none.
                    let start = match (by, line.src) {
                        (Some(_), _) => Some(at),
                        (None, None) => None,
                        (None, Some(src)) => Some(unit.filter(|(written, _)| *written == src).map_or(at, |(_, start)| start)),
                    };
                    unit = line.src.filter(|_| by.is_none()).zip(start);
                    rows.push_in(row(l), line.height() + edges + if under == Some(l) { editor } else { 0.0 }, start);
                }
            }
        }
    };
    // Comments and events by time. Nothing goes before the description, though commits can be older.
    let opened = pr.conversation.first().map_or("", |c| c.at.as_str());
    let mut events = pr.events.iter().enumerate().filter(|_| folds.activity).peekable();
    for (i, c) in pr.conversation.iter().enumerate() {
        while let Some((e, _)) = events.next_if(|(_, e)| i > 0 && e.at.as_str().max(opened) < c.at.as_str()) {
            rows.push(Row::Event(e), EVENT_H);
        }
        push_box(&mut rows, &|l| Row::Note(i, l), std::slice::from_ref(c));
        for t in (0..pr.threads.len()).filter(|&t| pr.threads[t].note == Some(i)) {
            rows.push(Row::Raised(t), EVENT_H);
        }
    }
    for (e, _) in events {
        rows.push(Row::Event(e), EVENT_H);
    }
    // Your review comes last, where GitHub will put it.
    if slot.is_some_and(|s| s.draft.is_none() && s.inline.is_none() && s.below.is_none()) {
        rows.push(Row::Editor, editor_h);
    } else if let Some(body) = verdict {
        let lines = if body.is_empty() { 0 } else { wrap(body, box_cols).len() };
        rows.push(Row::Verdict, box_h(1 + lines));
    } else {
        rows.push(Row::Compose, box_h(1));
    }
    let draft_h = |d: usize| box_h(1 + wrap(&drafts[d].body, box_cols).len());

    let mut threads_at: HashMap<(&str, Side, u32), Vec<usize>> = HashMap::new();
    for (t, thread) in pr.threads.iter().enumerate() {
        if let Some(line) = thread.line {
            threads_at.entry((&thread.path, thread.side, line)).or_default().push(t);
        }
    }
    let mut drafts_at: HashMap<(&str, Side, u32), Vec<usize>> = HashMap::new();
    for (d, draft) in drafts.iter().enumerate() {
        drafts_at.entry((&draft.path, draft.side, draft.line)).or_default().push(d);
    }
    let slot_at = slot.and_then(|s| s.draft).map(|d| (d.path.as_str(), d.side, d.line));
    let mut placed_threads = vec![false; pr.threads.len()];

    for (f, file) in pr.files.iter().enumerate().filter(|(_, file)| file.mine || !owned_only) {
        rows.push(Row::File(f), FILE_H);
        if folds.files.contains(&f) {
            continue;
        }
        if file.hunks.is_empty() {
            rows.push(Row::NoDiff(f), LINE_H + 2.0 * BOX_GAP);
        }
        for (h, hunk) in file.hunks.iter().enumerate() {
            rows.push(Row::Hunk(f, h), LINE_H);
            for (l, line) in hunk.lines.iter().enumerate() {
                rows.push(Row::Line(f, h, l), wrap(&line.text, cols).len() as f64 * LINE_H);
                let (side, n) = line.anchor();
                let at = (file.path.as_str(), side, n);
                for &t in threads_at.get(&at).into_iter().flatten() {
                    placed_threads[t] = true;
                    push_box(&mut rows, &|l| Row::Thread(t, l), &pr.threads[t].comments);
                }
                for &d in drafts_at.get(&at).into_iter().flatten() {
                    if slot.is_some_and(|s| s.replaces == Some(d)) {
                        rows.push(Row::Editor, editor_h);
                    } else {
                        rows.push(Row::Draft(d), draft_h(d));
                    }
                }
                if slot_at == Some(at) && slot.is_some_and(|s| s.replaces.is_none()) {
                    rows.push(Row::Editor, editor_h);
                }
            }
        }
        if file.more_below() {
            rows.push(Row::More(f), LINE_H);
        }
        let outdated: Vec<usize> = (0..pr.threads.len()).filter(|&t| !placed_threads[t] && pr.threads[t].path == file.path).collect();
        if !outdated.is_empty() {
            rows.push(Row::Outdated(f), LINE_H + 2.0 * BOX_GAP);
            for t in outdated {
                push_box(&mut rows, &|l| Row::Thread(t, l), &pr.threads[t].comments);
            }
        }
    }
    rows
}

/// A hunk's header, and how many lines of the file are hidden above it.
pub fn hunk_text(file: &crate::model::File, h: usize) -> String {
    match crate::diff::hidden_above(&file.hunks, h) {
        0 => file.hunks[h].header.clone(),
        1 => format!("{}   ↑ 1 more line", file.hunks[h].header),
        n => format!("{}   ↑ {n} more lines", file.hunks[h].header),
    }
}

/// The row after a file's last hunk: how many lines are below it, once that's known.
pub fn more_text(file: &crate::model::File) -> String {
    match file.lines.map(|n| crate::diff::hidden_below(&file.hunks, n)) {
        Some(1) => "↓ 1 more line".into(),
        Some(n) => format!("↓ {n} more lines"),
        None => "↓ more lines".into(),
    }
}

/// Room before an author's name, where their profile picture goes.
pub const AVATAR_W: f64 = 20.0;

/// The lines of a box of comments: each comment's author, then its body. `open` says whether a <details>
/// shows what's inside it, by which comment it's in and which of that comment's <details> it is.
/// Author lines come with their comment, for its author's picture and time.
pub fn said<'c>(comments: &'c [Comment], width: f64, open: &dyn Fn(usize, usize) -> bool, measure: markdown::Measure) -> Vec<(markdown::Line, Option<&'c Comment>)> {
    let author = |c: &Comment| {
        // What's waiting to be written says so: a reply that isn't sent yet, or an edit.
        let waiting = match &c.written {
            Some(written) if c.edited && written.path.ends_with("/replies") => " · not sent",
            _ if c.edited => " · edited",
            _ => "",
        };
        let (text, style) = (format!("{}{waiting}{}", c.author, if c.resolved { " · ✓ resolved" } else { "" }), markdown::Style::Bold);
        let w = text.chars().map(|ch| measure(style, 1.0, ch)).sum();
        markdown::Line::new(vec![markdown::Span { text, style, url: None, x: AVATAR_W, w }], 1.0)
    };
    comments
        .iter()
        .enumerate()
        .flat_map(|(i, c)| std::iter::once((author(c), Some(c))).chain(markdown::lines(&c.body, width, &|nth| open(i, nth), measure).into_iter().map(|l| (l, None))))
        .collect()
}

/// The comments in the box a Thread or Note row is part of.
pub fn comments(pr: &Pr, row: Row) -> &[Comment] {
    match row {
        Row::Thread(t, _) => &pr.threads[t].comments,
        Row::Note(n, _) => std::slice::from_ref(&pr.conversation[n]),
        _ => &[],
    }
}

/// How a reviewer, or a group of code owners, stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Approved,
    ChangesRequested,
    Waiting,
    /// A request about to be made.
    Adding,
    /// A request about to be taken back.
    Removing,
}

/// One reviewer, or one group of code owners, shown under a PR's title.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub mark: Mark,
    pub name: String,
    pub note: String,
    /// A group of code owners, rather than a reviewer.
    pub owners: bool,
    /// The review request this is, which can be taken back.
    pub request: Option<String>,
    /// Each name shown and its picture: one for a reviewer, each owner for a group of code owners.
    pub faces: Vec<(String, String)>,
}

/// Who has reviewed, then who's been asked to, then the code owner groups nobody is reviewing for, waiting ones
/// first. A group whose owner is a reviewer (by login, team, or the team their review counted for) shows on that
/// reviewer's line instead. `me` is your login and teams; `pending` are request changes not written yet.
pub fn reviewers(summary: Option<&Summary>, needs: &[Need], me: &[String], pending: Option<&Requests>) -> Vec<Entry> {
    let removing = |name: &str| pending.is_some_and(|p| p.remove.contains(name));
    struct Person {
        mark: Mark,
        name: String,
        /// The names that count for them as a code owner.
        owns_as: Vec<String>,
        notes: Vec<String>,
        request: bool,
        avatar: String,
    }
    let reviewed = summary.into_iter().flat_map(|s| &s.reviews).map(|r| {
        let mark = if r.approved { Mark::Approved } else { Mark::ChangesRequested };
        let notes = if r.teams.is_empty() { vec![] } else { vec![format!("for {}", r.teams.join(", "))] };
        let owns_as = std::iter::once(r.login.clone()).chain(r.teams.clone()).collect();
        Person { mark, name: r.login.clone(), owns_as, notes, request: false, avatar: r.avatar.clone() }
    });
    let asked = summary.into_iter().flat_map(|s| &s.requested).map(|r| {
        let mark = if removing(&r.name) { Mark::Removing } else { Mark::Waiting };
        let notes = if r.code_owner { vec!["code owner".to_string()] } else { vec![] };
        Person { mark, name: r.name.clone(), owns_as: vec![r.name.clone()], notes, request: true, avatar: r.avatar.clone() }
    });
    let adding = pending.into_iter().flat_map(|p| &p.add).map(|name| Person {
        mark: Mark::Adding,
        name: name.clone(),
        owns_as: vec![name.clone()],
        notes: vec![],
        request: true,
        avatar: avatar_of(name),
    });
    let mut people: Vec<Person> = reviewed.chain(asked).chain(adding).collect();
    // Code owner groups go on the line of the first person who owns code for them.
    let mut owned = vec![(0, false); people.len()];
    let mut groups: Vec<&Need> = Vec::new();
    for need in needs {
        match people.iter().position(|p| need.includes(&p.owns_as)) {
            Some(i) => owned[i] = (owned[i].0 + need.files, owned[i].1 || need.includes(me)),
            None => groups.push(need),
        }
    }
    for (person, &(files_owned, yours)) in people.iter_mut().zip(&owned) {
        let notes = &mut person.notes;
        if files_owned > 0 {
            if !notes.iter().any(|n| n == "code owner") {
                notes.push("code owner".into());
            }
            notes.push(files(files_owned));
        }
        if yours {
            notes.push("yours".into());
        }
        match person.mark {
            Mark::Removing => notes.push("to take back".into()),
            Mark::Adding => notes.push("to ask".into()),
            _ => {}
        }
    }
    let note = |notes: &[String]| notes.iter().map(|n| format!(" · {n}")).collect();
    let people = people.into_iter().map(|p| Entry {
        mark: p.mark,
        note: note(&p.notes),
        request: p.request.then(|| p.name.clone()),
        faces: vec![(p.name.clone(), p.avatar)],
        name: p.name,
        owners: false,
    });
    groups.sort_by_key(|n| n.approved);
    let owners = groups.into_iter().map(|n| {
        let yours = if n.includes(me) { vec!["yours".to_string()] } else { vec![] };
        Entry {
            mark: if n.approved { Mark::Approved } else { Mark::Waiting },
            name: n.owners.iter().map(|o| o.trim_start_matches('@')).collect::<Vec<_>>().join(" or "),
            faces: n.owners.iter().map(|o| o.trim_start_matches('@')).map(|o| (o.to_string(), avatar_of(o))).collect(),
            note: note(&[vec![files(n.files)], yours].concat()),
            owners: true,
            request: None,
        }
    });
    people.chain(owners).collect()
}

/// The reviewers folded onto two lines: the people, then the code owners. Either can be empty.
pub fn folded_lines(entries: &[Entry]) -> [Vec<&Entry>; 2] {
    [entries.iter().filter(|e| !e.owners).collect(), entries.iter().filter(|e| e.owners).collect()]
}

pub fn files(n: usize) -> String {
    if n == 1 { "1 file".into() } else { format!("{n} files") }
}

/// Rows `{` and `}` stop at: the title, your review, files, comment boxes and drafts.
pub fn object(row: Row) -> bool {
    matches!(row, Row::Title | Row::Reviewers | Row::Reviewer(0) | Row::Verdict | Row::Compose | Row::File(_) | Row::Thread(_, 0) | Row::Note(_, 0) | Row::Draft(_))
}

/// The rows the cursor at row `i` covers: on a comment's first line, the whole comment; below it, the
/// written line, table or code block the row is part of.
pub fn selection(rows: &Rows<Row>, i: usize) -> RangeInclusive<usize> {
    match rows.rows[i] {
        Row::Thread(_, 0) | Row::Note(_, 0) => box_rows(&rows.rows, i),
        _ => rows.unit(i),
    }
}

/// The rows of the comment box that row `i` is in, or just `i` when it's not in one.
pub fn box_rows(rows: &[Row], i: usize) -> RangeInclusive<usize> {
    let start = match rows[i] {
        Row::Thread(_, l) | Row::Note(_, l) => i - l,
        _ => return i..=i,
    };
    let same = |r: Row| matches!((r, rows[start]), (Row::Thread(a, _), Row::Thread(b, 0)) | (Row::Note(a, _), Row::Note(b, 0)) if a == b);
    let end = (start..rows.len()).take_while(|&j| same(rows[j])).last().unwrap_or(start);
    start..=end
}

/// What you've dealt with on a PR: each file, thread and comment by a name for it, with what it was when you
/// did. One that has changed since is yours to deal with again.
pub type Dealt = BTreeMap<String, String>;

/// The name `Dealt` has for the file, thread or comment that starts at `row`, and what it is now: a file's
/// contents, or how much has been said.
pub fn stamp(pr: &Pr, row: Row) -> Option<(String, String)> {
    match row {
        Row::File(f) => Some((format!("file:{}", pr.files[f].path), pr.files[f].sha.clone())),
        Row::Thread(t, 0) => Some((format!("thread:{}", pr.threads[t].id), pr.threads[t].comments.len().to_string())),
        Row::Note(n, 0) => Some((format!("note:{}:{}", pr.conversation[n].author, pr.conversation[n].at), pr.conversation[n].body.len().to_string())),
        _ => None,
    }
}

/// The files, threads and comments of `pr` that `dealt` says you've dealt with, each by its first row.
pub fn dealt_rows(pr: &Pr, dealt: &Dealt) -> BTreeSet<Row> {
    let files = (0..pr.files.len()).map(Row::File);
    let threads = (0..pr.threads.len()).map(|t| Row::Thread(t, 0));
    let notes = (0..pr.conversation.len()).map(|n| Row::Note(n, 0));
    files.chain(threads).chain(notes).filter(|&row| stamp(pr, row).is_some_and(|(name, now)| dealt.get(&name) == Some(&now))).collect()
}

/// Whether what someone (`by`) did at `at` is news: it came after `since`, when you last looked at the PR, and
/// you didn't do it yourself. Times are ISO, so they compare as text.
pub fn newer(at: &str, by: &str, since: Option<&str>, me: &str) -> bool {
    since.is_some_and(|since| at > since && by != me)
}

/// The comments, threads and events of `pr` that are news since you last looked, each by its first row.
pub fn news(pr: &Pr, since: Option<&str>, me: &str) -> BTreeSet<Row> {
    let new = |c: &Comment| newer(&c.at, c.login(), since, me);
    let notes = (0..pr.conversation.len()).filter(|&n| new(&pr.conversation[n])).map(|n| Row::Note(n, 0));
    let threads = (0..pr.threads.len()).filter(|&t| pr.threads[t].comments.iter().any(new)).map(|t| Row::Thread(t, 0));
    let events = (0..pr.events.len()).filter(|&e| newer(&pr.events[e].at, &pr.events[e].actor, since, me)).map(Row::Event);
    notes.chain(threads).chain(events).collect()
}

/// What's left to deal with on `pr`, in the order to go through it: the files you own, then the other files,
/// then the threads nobody has resolved. `done` is what's dealt with.
pub fn todo(pr: &Pr, done: &BTreeSet<Row>, owned_only: bool) -> Vec<Row> {
    let files = |mine: bool| (0..pr.files.len()).filter(move |&f| pr.files[f].mine == mine).map(Row::File);
    let open = |t: &usize| !pr.threads[*t].comments.first().is_some_and(|c| c.resolved);
    let threads = (0..pr.threads.len()).filter(open).map(|t| Row::Thread(t, 0));
    files(true).chain(files(false).filter(|_| !owned_only)).chain(threads).filter(|row| !done.contains(row)).collect()
}

/// The file, thread or comment that row `i` is part of, by its first row.
pub fn object_of(rows: &[Row], i: usize) -> Row {
    match rows[i] {
        Row::Thread(..) | Row::Note(..) => rows[*box_rows(rows, i).start()],
        _ => rows[outer(rows, i)],
    }
}

/// The outermost object row `i` is part of: its file, or its comment box when that's not in a file, or itself.
pub fn outer(rows: &[Row], i: usize) -> usize {
    match rows[i] {
        Row::Title | Row::Reviewers | Row::Reviewer(_) | Row::Verdict | Row::Compose => i,
        Row::Note(..) => *box_rows(rows, i).start(),
        _ => (0..=i).rev().find(|&j| matches!(rows[j], Row::File(_))).unwrap_or(i),
    }
}

fn box_h(lines: usize) -> f64 {
    2.0 * BOX_GAP + 2.0 * BOX_PAD + lines as f64 * LINE_H
}

/// Where a motion takes the cursor, keeping to rows that `ok` accepts. `page` is the screen height.
pub fn motion<R: Copy>(rows: &Rows<R>, cursor: usize, action: Action, count: Option<usize>, page: f64, ok: &dyn Fn(R) -> bool) -> Option<usize> {
    use modeline::rows::Motion;
    let motion = match action {
        Action::Down => Motion::Down,
        Action::Up => Motion::Up,
        Action::Top => Motion::Top,
        Action::Bottom => Motion::Bottom,
        Action::HalfDown => Motion::HalfDown,
        Action::HalfUp => Motion::HalfUp,
        Action::PageDown => Motion::PageDown,
        Action::PageUp => Motion::PageUp,
        _ => return None,
    };
    modeline::rows::motion(rows, cursor, motion, count, page, ok)
}

/// Where row `i` of one layout of a PR is in another, given each row's text: the same row, or for a line of a
/// comment box, the line in the same box with the same text (counting repeats), since <details> shift lines.
/// The folded reviewers and the first unfolded one stand for each other.
pub fn place(from: &[Row], from_texts: &[String], i: usize, to: &[Row], to_texts: &[String]) -> Option<usize> {
    let at = |row: Row| to.iter().position(|&r| r == row);
    match from[i] {
        Row::Thread(..) | Row::Note(..) => {
            let start = at(from[*box_rows(from, i).start()])?;
            // A <details> summary's marker shows whether it's open.
            let plain = |t: &str| t.trim_start_matches(['▸', '▾', ' ']).to_string();
            let text = plain(&from_texts[i]);
            let repeats = (*box_rows(from, i).start()..i).filter(|&j| plain(&from_texts[j]) == text).count();
            box_rows(to, start).filter(|&j| plain(&to_texts[j]) == text).nth(repeats)
        }
        Row::Reviewers => at(Row::Reviewer(0)),
        Row::Reviewer(_) => at(from[i]).or_else(|| at(Row::Reviewers)),
        row => at(row),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qualifier_values_follow_the_colon() {
        assert_eq!(qualifier_pieces("is:pr -author:@me fix"), [("is:", false), ("pr ", true), ("-author:", false), ("@me ", true), ("fix", false)]);
        assert_eq!(qualifier_pieces("GitHub notifications"), [("GitHub ", false), ("notifications", false)]);
    }
    use crate::diff;
    use crate::model::{Event, Folder, File, Opinion, Request, Thread};

    const FIT: Fit = Fit { cols: 80, text_w: 560.0, measure: &|_, _, _| 7.0 };

    fn sample() -> Pr {
        let file = |path: &str, patch: &str| File {
            path: path.into(),
            from: None,
            status: "modified".into(),
            additions: 1,
            deletions: 1,
            hunks: diff::parse(patch),
            mine: false,
            generated: false,
            lines: None,
            sha: "s1".into(),
        };
        let thread = |line| Thread {
            id: 0,
            node: String::new(),
            resolved: false,
            path: "a.rs".into(),
            side: Side::Right,
            line,
            note: None,
            comments: vec![Comment { author: "x".into(), decision: None, avatar: String::new(), body: "why".into(), at: String::new(), url: String::new(), written: None, edited: false, resolved: false }],
        };
        Pr {
            key: "o/r#1".into(),
            title: "T".into(),
            titled: "T".into(),
            author: "a".into(),
            head: "abc".into(),
            from: "fix".into(),
            into: "main".into(),
            url: String::new(),
            files: vec![file("a.rs", "@@ -1,2 +1,2 @@\n-old\n+new\n same"), file("b.bin", "")],
            threads: vec![thread(Some(1)), thread(None)],
            conversation: Vec::new(),
            events: Vec::new(),
            subscription: None,
            status: None,
            body: String::new(),
            description: None,
            described: false,
        }
    }

    #[test]
    fn comments_sit_under_their_line_and_outdated_ones_at_the_end() {
        let draft = Draft { path: "a.rs".into(), side: Side::Left, line: 1, start: None, body: "x".into() };
        let rows = pr(&sample(), &[draft], None, &Folds::default(), None, &FIT, false, None);
        use Row::{File as F, Hunk, Line, NoDiff, Outdated, Thread as T, Title};
        assert_eq!(
            rows.rows,
            [
                Title,
                Row::Compose,
                F(0),
                Hunk(0, 0),
                Line(0, 0, 0),
                Row::Draft(0),
                Line(0, 0, 1),
                T(0, 0),
                T(0, 1),
                Line(0, 0, 2),
                Row::More(0),
                Outdated(0),
                T(1, 0),
                T(1, 1),
                F(1),
                NoDiff(1)
            ]
        );
    }

    #[test]
    fn events_sit_among_comments_by_time() {
        let mut sample = sample();
        let note = |at: &str| Comment { author: "b".into(), decision: None, avatar: String::new(), body: "hi".into(), at: at.into(), url: String::new(), written: None, edited: false, resolved: false };
        let event = |at: &str| Event { actor: "a".into(), avatar: String::new(), action: "x".into(), subject: None, detail: String::new(), at: at.into(), url: String::new() };
        sample.conversation = vec![note("2"), note("4")];
        sample.events = vec![event("1"), event("3"), event("5")];
        let rows = pr(&sample, &[], None, &Folds { activity: true, ..Folds::default() }, None, &FIT, false, None);
        use Row::{Event as E, Note as N};
        assert_eq!(rows.rows[1..9], [N(0, 0), N(0, 1), E(0), E(1), N(1, 0), N(1, 1), E(2), Row::Compose], "a commit older than the PR still comes after it");
    }

    #[test]
    fn a_verdict_ends_the_timeline() {
        let mut sample = sample();
        sample.conversation.push(Comment { author: "b".into(), decision: None, avatar: String::new(), body: "hi".into(), at: String::new(), url: String::new(), written: None, edited: false, resolved: false });
        let rows = pr(&sample, &[], Some("lgtm"), &Folds::default(), None, &FIT, false, None);
        assert_eq!(rows.rows[..5], [Row::Title, Row::Note(0, 0), Row::Note(0, 1), Row::Verdict, Row::File(0)]);
        assert_eq!(rows.h(3), box_h(2));
    }

    #[test]
    fn reviewers_fold_to_a_line_each_for_people_and_owners() {
        let summary = Summary {
            requested: vec![Request { name: "me".into(), code_owner: true, avatar: String::new() }],
            reviews: vec![Opinion { login: "bob".into(), approved: true, teams: vec!["o/web".into()], avatar: String::new() }],
            ..Summary::default()
        };
        let needs = [
            Need { owners: vec!["@o/data".into(), "@me".into()], files: 2, approved: false },
            Need { owners: vec!["@o/web".into()], files: 1, approved: true },
            Need { owners: vec!["@o/infra".into()], files: 3, approved: false },
        ];
        let pending = Requests { add: BTreeSet::from(["carol".to_string()]), remove: BTreeSet::from(["me".to_string()]) };
        let entries = reviewers(Some(&summary), &needs, &["o/data".into()], Some(&pending));
        let shown: Vec<_> = entries.iter().map(|e| (e.mark, e.name.as_str(), e.note.as_str(), e.request.is_some())).collect();
        assert_eq!(
            shown,
            [
                (Mark::Approved, "bob", " · for o/web · code owner · 1 file", false),
                (Mark::Removing, "me", " · code owner · 2 files · yours · to take back", true),
                (Mark::Adding, "carol", " · to ask", true),
                (Mark::Waiting, "o/infra", " · 3 files", false),
            ],
            "groups join the reviewer who owns code for them"
        );
        let rows = pr(&sample(), &[], None, &Folds::default(), None, &FIT, false, Some(&entries));
        assert_eq!(rows.rows[..3], [Row::Title, Row::Reviewers, Row::Compose]);
        assert_eq!(rows.h(1), 2.0 * REVIEWERS_LINE_H + BOX_GAP);
        let open = Folds { reviewers: true, ..Folds::default() };
        let rows = pr(&sample(), &[], None, &open, None, &FIT, false, Some(&entries));
        assert_eq!(rows.rows[..6], [Row::Title, Row::Reviewer(0), Row::Reviewer(1), Row::Reviewer(2), Row::Reviewer(3), Row::Compose]);
        let none = pr(&sample(), &[], None, &Folds::default(), None, &FIT, false, Some(&[]));
        assert_eq!(none.rows[..3], [Row::Title, Row::Reviewers, Row::Compose], "with none, there's still a row to ask for one from");
    }

    #[test]
    fn owned_only_leaves_out_files_you_dont_own() {
        let mut sample = sample();
        sample.files[1].mine = true;
        let rows = pr(&sample, &[], None, &Folds::default(), None, &FIT, true, None);
        assert_eq!(rows.rows, [Row::Title, Row::Compose, Row::File(1), Row::NoDiff(1)]);
    }

    #[test]
    fn boxes_take_a_row_per_line_and_count_as_one_object() {
        let rows = pr(&sample(), &[], None, &Folds::default(), None, &FIT, false, None);
        assert_eq!(rows.rows[6..8], [Row::Thread(0, 0), Row::Thread(0, 1)]);
        assert_eq!(rows.h(6) + rows.h(7), box_h(2));
        assert_eq!(box_rows(&rows.rows, 7), 6..=7);
        assert_eq!(box_rows(&rows.rows, 4), 4..=4);
        assert_eq!(outer(&rows.rows, 7), 2, "a thread is in its file");
        let objects: Vec<_> = rows.rows.iter().copied().filter(|&r| object(r)).collect();
        assert_eq!(objects, [Row::Title, Row::Compose, Row::File(0), Row::Thread(0, 0), Row::Thread(1, 0), Row::File(1)]);
    }

    #[test]
    fn folds_hit_objects_in_object_mode_and_details_in_line_mode() {
        let sample = sample();
        let rows = pr(&sample, &[], None, &Folds::default(), None, &FIT, false, None);
        let mut folds = Folds::default();
        folds.apply(&rows.rows, 7..=7, true, FoldTo::Toggle);
        assert_eq!(folds.boxes, BTreeSet::from([Row::Thread(0, 0)]), "a box folds by its first row");
        let folded = pr(&sample, &[], None, &folds, None, &FIT, false, None);
        assert_eq!(folded.rows[6..8], [Row::Thread(0, 0), Row::Line(0, 0, 2)], "to one line");
        folds.apply(&rows.rows, 0..=rows.rows.len() - 1, true, FoldTo::Close);
        assert_eq!(folds.files, BTreeSet::from([0, 1]));
        folds.apply(&rows.rows, 6..=6, false, FoldTo::Open);
        assert_eq!(folds.details, BTreeSet::from([Row::Thread(0, 0)]));
        folds.apply(&rows.rows, 4..=4, false, FoldTo::Toggle);
        assert_eq!(folds.files, BTreeSet::from([0, 1]), "line mode leaves files alone");
    }

    #[test]
    fn place_finds_box_lines_by_text() {
        let from = [Row::Title, Row::Note(0, 0), Row::Note(0, 1), Row::Note(0, 2), Row::Reviewers];
        let from_texts = ["T", "a", "▸ more", "x", "R"].map(String::from).to_vec();
        let to = [Row::Title, Row::Reviewer(0), Row::Note(0, 0), Row::Note(0, 1), Row::Note(0, 2), Row::Note(0, 3)];
        let to_texts = ["T", "r", "a", "▾ more", "hidden", "x"].map(String::from).to_vec();
        assert_eq!(place(&from, &from_texts, 2, &to, &to_texts), Some(3), "the summary, open or closed");
        assert_eq!(place(&from, &from_texts, 3, &to, &to_texts), Some(5));
        assert_eq!(place(&to, &to_texts, 4, &from, &from_texts), None, "hidden by closed <details>");
        assert_eq!(place(&from, &from_texts, 4, &to, &to_texts), Some(1));
    }



    #[test]
    fn editor_takes_the_place_of_the_draft_it_edits() {
        let draft = Draft { path: "a.rs".into(), side: Side::Left, line: 1, start: None, body: "x".into() };
        let slot = Slot { draft: Some(&draft), replaces: Some(0), lines: 3, inline: None, below: None };
        let rows = pr(&sample(), &[draft.clone()], None, &Folds { files: BTreeSet::from([1]), ..Folds::default() }, Some(&slot), &FIT, false, None);
        assert_eq!(rows.rows[5], Row::Editor);
        assert_eq!(*rows.rows.last().unwrap(), Row::File(1), "folded");
    }

    #[test]
    fn motions_skip_rows_they_cant_land_on() {
        let rows = pr(&sample(), &[], None, &Folds::default(), None, &FIT, false, None);
        let lines = |r: Row| matches!(r, Row::Line(..));
        assert_eq!(motion(&rows, 4, Action::Down, Some(2), 0.0, &lines), Some(8));
        assert_eq!(motion(&rows, 4, Action::Up, None, 0.0, &lines), Some(4), "stays at the first");
        assert_eq!(motion(&rows, 0, Action::Bottom, Some(2), 0.0, &lines), Some(5));
    }

    #[test]
    fn whats_dealt_with_leaves_the_todo_list_until_it_changes() {
        let mut pr = sample();
        pr.files[1].mine = true;
        pr.threads[1].id = 1;
        assert_eq!(todo(&pr, &BTreeSet::new(), false), [Row::File(1), Row::File(0), Row::Thread(0, 0), Row::Thread(1, 0)], "yours first");
        assert_eq!(todo(&pr, &BTreeSet::new(), true), [Row::File(1), Row::Thread(0, 0), Row::Thread(1, 0)]);
        let dealt: Dealt = [Row::File(0), Row::Thread(1, 0)].into_iter().filter_map(|row| stamp(&pr, row)).collect();
        let done = dealt_rows(&pr, &dealt);
        assert_eq!(todo(&pr, &done, false), [Row::File(1), Row::Thread(0, 0)]);
        pr.files[0].sha = "s2".into();
        pr.threads[0].comments[0].resolved = true;
        assert_eq!(todo(&pr, &dealt_rows(&pr, &dealt), false), [Row::File(1), Row::File(0)], "a file that changed is back, and a resolved thread is gone");
        let rows = super::pr(&pr, &[], None, &Folds::default(), None, &FIT, false, None).rows;
        let line = rows.iter().position(|r| matches!(r, Row::Line(..))).unwrap();
        assert_eq!(object_of(&rows, line), Row::File(0));
    }

    #[test]
    fn news_is_what_others_did_since_you_last_looked() {
        let mut pr = sample();
        let first = pr.threads[0].comments[0].clone();
        let said = |by: &str, at: &str| Comment { author: by.into(), at: at.into(), ..first.clone() };
        pr.threads[0].comments = vec![said("x", "2026-01-01T00:00:00Z"), said("y · approved", "2026-01-03T00:00:00Z")];
        pr.threads[1].comments = vec![said("me", "2026-01-03T00:00:00Z")];
        pr.conversation = vec![said("x", "2026-01-01T00:00:00Z")];
        let since = Some("2026-01-02T00:00:00.000Z");
        assert_eq!(news(&pr, since, "me"), BTreeSet::from([Row::Thread(0, 0)]), "a reply makes its thread news, and what you wrote isn't");
        assert!(news(&pr, None, "me").is_empty(), "nothing is news the first time you look");
    }

    #[test]
    fn an_edited_description_shows_in_place_of_githubs() {
        let mut pr = sample();
        let before = pr.conversation.len();
        let path = pr.description_path();
        let with = |text: &'static str| move |p: &str| (p == "repos/o/r/pulls/1").then_some(text);
        assert_eq!(path, "repos/o/r/pulls/1");
        pr.apply(with("new words"), "me");
        assert_eq!((pr.conversation.len(), pr.conversation[0].body.as_str()), (before + 1, "new words"), "none before, so it's added");
        assert!(pr.conversation[0].edited);
        pr.apply(with("newer"), "me");
        assert_eq!((pr.conversation.len(), pr.conversation[0].body.as_str()), (before + 1, "newer"));
        pr.apply(|_| None, "me");
        assert_eq!(pr.conversation.len(), before, "back to how GitHub has it");
    }

    #[test]
    fn a_changed_title_shows_until_its_taken_back() {
        let mut pr = sample();
        let (was, path) = (pr.title.clone(), pr.title_path());
        assert_eq!(path, "repos/o/r/pulls/1#title");
        pr.apply(|p| (p == "repos/o/r/pulls/1#title").then_some("A better title"), "me");
        assert_eq!((pr.title.as_str(), pr.titled.as_str()), ("A better title", was.as_str()));
        pr.apply(|_| None, "me");
        assert_eq!(pr.title, was);
    }

    #[test]
    fn a_reply_waiting_to_be_sent_shows_last_in_its_thread() {
        let mut pr = sample();
        let (before, path) = (pr.threads[0].comments.len(), pr.reply_path(pr.threads[0].id));
        let with = |text: &'static str| { let path = path.clone(); move |p: &str| (p == path).then_some(text) };
        pr.apply(with("on it"), "me");
        pr.apply(with("on it now"), "me");
        let last = pr.threads[0].comments.last().unwrap();
        assert_eq!((pr.threads[0].comments.len(), last.author.as_str(), last.body.as_str(), last.edited), (before + 1, "me", "on it now", true), "once, however often it's applied");
        assert_eq!(last.written.as_ref().map(|w| w.path.as_str()), Some(path.as_str()), "so editing it edits the reply");
        pr.apply(|_| None, "me");
        assert_eq!(pr.threads[0].comments.len(), before, "taken back, it's gone");
    }


    #[test]
    fn inbox_lists_sections_then_notifications_by_reason_newest_first() {
        let n = |reason: &str, at: &str, pr: Option<u64>, section: Option<usize>| Notification {
            id: at.into(),
            reason: reason.into(),
            unread: true,
            updated_at: at.into(),
            title: String::new(),
            repo: "o/r".into(),
            pr,
            issue: None,
            url: String::new(),
            section,
        };
        let sections = crate::rc::parse("section Mine author:@me\nsection Inbox notifications", |_| Ok(())).unwrap().sections;
        let notifications = [
            n("author", "1", None, None),
            n("review_requested", "2", None, None),
            n("review_requested", "3", Some(7), None),
            n("subscribed", "4", None, None),
            n("", "5", Some(7), Some(0)),
        ];
        let (rows, headings) = inbox(&sections, &notifications, &BTreeSet::new(), &BTreeSet::new(), false, &BTreeMap::new(), None);
        use InboxRow::*;
        assert_eq!(rows.rows, [Group(0), Item(4), Group(1), Group(2), Item(2), Item(1), Group(3), Item(0), Group(4), Item(3)], "#7 shows in both");
        let titles: Vec<(&str, usize, usize)> = headings.iter().map(|h| (h.title.as_str(), h.count, h.depth)).collect();
        assert_eq!(titles, [("Mine", 1, 0), ("Inbox", 4, 0), ("Review requested", 2, 1), ("Your PRs", 1, 1), ("Other", 1, 1)]);
        assert_eq!(rows.first_below(TOP_H + GROUP_H + 1.0), 1);
        assert_eq!(headings_over(&rows.rows, &headings, 5, None), [2, 1], "a notification is under its group and section");
        // As tabs, a section's rows show without its heading, and the headings are the same.
        let (tab, tab_headings) = inbox(&sections, &notifications, &BTreeSet::from(["Inbox".to_string()]), &BTreeSet::new(), false, &BTreeMap::new(), Some(1));
        assert_eq!((tab.rows.clone(), tab_headings == headings), (vec![Group(2), Item(2), Item(1), Group(3), Item(0), Group(4), Item(3)], true));
        assert_eq!((tab.tops[0], super::sections(&headings)), (TOP_H + TABS_H, vec![0, 1]));
        assert_eq!(headings_over(&tab.rows, &headings, 1, Some(1)), [2, 1], "its rows are still under it");
        let (other, _) = inbox(&sections, &notifications, &BTreeSet::new(), &BTreeSet::from(["o/r#7".to_string()]), false, &BTreeMap::new(), Some(0));
        assert!(other.rows.is_empty(), "an empty section has no rows");
        let (folded, _) = inbox(&sections, &notifications, &BTreeSet::from(["Review requested".to_string()]), &BTreeSet::new(), false, &BTreeMap::new(), None);
        assert_eq!(folded.rows, [Group(0), Item(4), Group(1), Group(2), Group(3), Item(0), Group(4), Item(3)], "a folded group keeps its heading");
        let (folded, _) = inbox(&sections, &notifications, &BTreeSet::from(["Inbox".to_string()]), &BTreeSet::new(), false, &BTreeMap::new(), None);
        assert_eq!(folded.rows, [Group(0), Item(4), Group(1)], "a folded section hides its groups");
        let hidden = BTreeSet::from(["o/r#7".to_string()]);
        let (rows, _) = inbox(&sections, &notifications, &BTreeSet::new(), &hidden, false, &BTreeMap::new(), None);
        assert_eq!(rows.rows[..4], [Group(0), Group(1), Group(2), Item(1)], "Mine still shows, empty; #7 shows nowhere");
        let (rows, headings) = inbox(&sections, &notifications, &BTreeSet::new(), &hidden, true, &BTreeMap::new(), None);
        assert_eq!((rows.rows.last(), headings.last().map(|h| h.title.as_str())), (Some(&Item(4)), Some("Hidden")));
        let later = Folder { name: "Later".into(), prs: vec!["o/r#1".into(), "o/r#9".into(), "o/r#3".into()] };
        let shelf = Shelf { loose: vec!["o/r#2".into()], folders: vec![later, Folder { name: "Empty".into(), prs: vec![] }] };
        let notifications = [n("", "1", Some(1), Some(0)), n("", "2", Some(2), Some(0)), n("", "3", Some(3), Some(0)), n("", "4", Some(4), Some(0))];
        let shelves = BTreeMap::from([("Mine".to_string(), shelf)]);
        let (rows, headings) = inbox(&sections, &notifications, &BTreeSet::new(), &BTreeSet::new(), false, &shelves, None);
        assert_eq!(rows.rows, [Group(0), Item(3), Item(1), Group(1), Item(0), Item(2), Group(2), Group(3)], "new PRs, placed ones, then folders in your order");
        assert_eq!((headings[1].title.as_str(), headings[1].count, headings[1].depth), ("Later", 2, 1));
        assert_eq!((headings[2].title.as_str(), headings[2].count), ("Empty", 0), "an empty folder still shows");
        assert_eq!((rows.h(6), rows.h(7)), (SUBGROUP_H + EMPTY_H, GROUP_H + EMPTY_H), "with room to say an open folder or section is empty");
        let closed = BTreeSet::from(["Empty".to_string()]);
        let (rows, _) = inbox(&sections, &notifications, &closed, &BTreeSet::new(), false, &shelves, None);
        assert_eq!(rows.h(6), SUBGROUP_H, "folded, it has nothing to say");
    }
}
