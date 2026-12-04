//! What's on screen, laid out: the views' headings and issues as rows, a view as a board's columns, and an
//! open issue's rows. Pure.

use std::collections::{BTreeMap, BTreeSet};

use modeline::draw::PAD;
use modeline::markdown::{self, Line};
pub use modeline::rows::{Rows, LINE_H};

use crate::model::{Detail, FieldIds, Group, Grouping, Issue};

pub use modeline::tabs::TABS_H;
/// Where the list's first row starts, under the tabs.
pub const TOP_H: f64 = TABS_H + 8.0;
/// A group's heading in a list.
pub const GROUP_H: f64 = 36.0;
pub const ITEM_H: f64 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ListRow {
    Group(usize),
    /// An issue: which view found it, and where in what that view found.
    Item(usize, usize),
}

/// A group's heading in a list.
#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    pub group: Group,
    pub count: usize,
    /// What it's called in the set of folded headings.
    pub fold: String,
}

/// What the heading of the group with `key` in the view called `view` is called in the set of folded headings.
pub fn fold_name(view: &str, key: &str) -> String {
    format!("{view}\n{key}")
}

/// The issues of `keys` that show, each with its place in `keys`. `issues` are as they will be once your
/// edits are written, and `fits` is the filter.
fn showing<'a>(keys: &[String], issues: &'a BTreeMap<String, Issue>, fits: &dyn Fn(&Issue) -> bool) -> Vec<(usize, &'a Issue)> {
    keys.iter().enumerate().filter_map(|(i, key)| Some((i, issues.get(key)?))).filter(|(_, issue)| fits(issue)).collect()
}

/// A view and what it found, for laying it out.
pub struct Found<'a> {
    /// Which of the views it is.
    pub view: usize,
    pub title: &'a str,
    pub grouping: Grouping,
    /// Its groups, in order.
    pub groups: &'a [Group],
    /// The keys its JQL found, in Jira's order.
    pub keys: &'a [String],
    /// Every issue as it will be once your edits are written.
    pub issues: &'a BTreeMap<String, Issue>,
    /// The filter.
    pub fits: &'a dyn Fn(&Issue) -> bool,
}

impl Found<'_> {
    /// The issues that show in each group, by their place in `keys`, in Jira's order.
    fn grouped(&self) -> Vec<(&Group, Vec<usize>)> {
        let shown = showing(self.keys, self.issues, self.fits);
        let under = |group: &Group| shown.iter().filter(|(_, issue)| self.grouping.of(issue) == group.key).map(|(i, _)| *i).collect();
        self.groups.iter().map(|group| (group, under(group))).collect()
    }
}

/// A view as a list: a heading for each group, then its issues. Headings in `folds` hide what's under them.
/// A group with no issues is left out, unless it's a sprint, which is somewhere to move issues to. A view
/// that isn't grouped has no headings.
pub fn list(found: &Found, folds: &BTreeSet<String>) -> (Rows<ListRow>, Vec<Heading>) {
    let mut rows = Rows::new(TOP_H);
    let mut titles = Vec::new();
    for (group, under) in found.grouped() {
        let fold = fold_name(found.title, &group.key);
        let folded = folds.contains(&fold);
        match found.grouping {
            Grouping::None => {}
            _ if under.is_empty() && found.grouping != Grouping::Sprint => continue,
            _ => {
                rows.push(ListRow::Group(titles.len()), GROUP_H);
                titles.push(Heading { group: group.clone(), count: under.len(), fold });
            }
        }
        for i in under.into_iter().filter(|_| !folded) {
            rows.push(ListRow::Item(found.view, i), ITEM_H);
        }
    }
    (rows, titles)
}

/// The heading row `i` is under, or is.
pub fn heading_over(rows: &[ListRow], i: usize) -> Option<usize> {
    rows[..=i.min(rows.len().checked_sub(1)?)].iter().rev().find_map(|row| match row {
        ListRow::Group(g) => Some(*g),
        ListRow::Item(..) => None,
    })
}

/// The rows of the group with heading `g`: its heading, then its issues.
pub fn group_rows(rows: &[ListRow], g: usize) -> Option<(usize, usize)> {
    let first = rows.iter().position(|row| *row == ListRow::Group(g))?;
    let after = rows[first + 1..].iter().position(|row| matches!(row, ListRow::Group(_))).map_or(rows.len(), |next| first + 1 + next);
    Some((first, after - 1))
}

/// Where a cursor and the other end of its selection go once their rows are laid out again from new data: on
/// the rows that hold the same issues. `keys` are each new row's issue, if it has one. A cursor whose issue is
/// gone stays at row `at`, as near as there is one, and a selection that has lost either end is dropped.
pub fn replaced(keys: &[Option<&str>], cursor: &str, anchor: Option<&str>, at: usize) -> (usize, Option<usize>) {
    let row_of = |key: &str| keys.iter().position(|has| *has == Some(key));
    match row_of(cursor) {
        Some(row) => (row, anchor.and_then(row_of)),
        None => (at.min(keys.len().saturating_sub(1)), None),
    }
}

/// A board's column: a group, and the cards in it by their place in what the view found.
#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub group: Group,
    pub cards: Vec<usize>,
}

/// A view as a board: a column for each of its groups, with cards or not.
pub fn board(found: &Found) -> Vec<Column> {
    found.grouped().into_iter().map(|(group, cards)| Column { group: group.clone(), cards }).collect()
}

/// Where a board's columns start, under the tabs, and how tall a column's heading is.
pub const BOARD_TOP: f64 = TABS_H + 12.0;
pub const COLUMN_HEAD: f64 = 36.0;
pub const COLUMN_GAP: f64 = 12.0;
pub const CARD_H: f64 = 84.0;
pub const CARD_GAP: f64 = 8.0;
const MIN_COLUMN_W: f64 = 220.0;

/// How wide each of `n` columns is on a screen `width` wide. Past what fits, the board scrolls sideways.
pub fn column_w(width: f64, n: usize) -> f64 {
    let n = n.max(1) as f64;
    ((width - 2.0 * PAD - (n - 1.0) * COLUMN_GAP) / n).max(MIN_COLUMN_W)
}

/// Where column `c` starts, and where its card `i` does, before any scrolling.
pub fn column_x(c: usize, column_w: f64) -> f64 {
    PAD + c as f64 * (column_w + COLUMN_GAP)
}

pub fn card_y(i: usize) -> f64 {
    BOARD_TOP + COLUMN_HEAD + i as f64 * (CARD_H + CARD_GAP)
}

/// How wide and tall the whole board is.
pub fn board_size(columns: &[Column], column_w: f64) -> (f64, f64) {
    let tallest = columns.iter().map(|c| c.cards.len()).max().unwrap_or(0);
    (column_x(columns.len(), column_w) - COLUMN_GAP + PAD, card_y(tallest) + PAD)
}

/// Which of `n` columns is at `x` across the board, before any scrolling.
pub fn column_at(n: usize, column_w: f64, x: f64) -> Option<usize> {
    let c = ((x - PAD) / (column_w + COLUMN_GAP)).floor();
    (c >= 0.0 && (c as usize) < n && x - column_x(c as usize, column_w) < column_w).then_some(c as usize)
}

/// How wide the button at the end of a column's heading is: it makes an issue in the column.
pub const NEW_W: f64 = 24.0;

/// The column whose button for a new issue is at a place on the board, before any scrolling.
pub fn new_at(n: usize, column_w: f64, x: f64, y: f64) -> Option<usize> {
    let c = column_at(n, column_w, x)?;
    let in_heading = (BOARD_TOP..BOARD_TOP + COLUMN_HEAD).contains(&y);
    (in_heading && x >= column_x(c, column_w) + column_w - NEW_W).then_some(c)
}

/// The column and card at a place on the board, before any scrolling.
pub fn card_at(columns: &[Column], column_w: f64, x: f64, y: f64) -> Option<(usize, usize)> {
    let c = column_at(columns.len(), column_w, x)?;
    let i = ((y - BOARD_TOP - COLUMN_HEAD) / (CARD_H + CARD_GAP)).floor();
    (i >= 0.0 && y - card_y(i as usize) < CARD_H && (i as usize) < columns[c].cards.len()).then_some((c, i as usize))
}

/// An issue's details: what Jira shows down its right side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    Status,
    Assignee,
    Reporter,
    Priority,
    Sprint,
    Points,
    Labels,
    Components,
    Versions,
    Parent,
    Created,
    Updated,
}

pub const FIELDS: [Field; 12] =
    [Field::Status, Field::Assignee, Field::Reporter, Field::Priority, Field::Sprint, Field::Points, Field::Labels, Field::Components, Field::Versions, Field::Parent, Field::Created, Field::Updated];

impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Field::Status => "Status",
            Field::Assignee => "Assignee",
            Field::Reporter => "Reporter",
            Field::Priority => "Priority",
            Field::Sprint => "Sprint",
            Field::Points => "Story points",
            Field::Labels => "Labels",
            Field::Components => "Components",
            Field::Versions => "Fix versions",
            Field::Parent => "Parent",
            Field::Created => "Created",
            Field::Updated => "Updated",
        }
    }

    /// What `issue` has for it. Times are as Jira writes them.
    pub fn value(self, issue: &Issue) -> String {
        match self {
            Field::Status => issue.status.clone(),
            Field::Assignee => issue.assignee.shown().to_string(),
            Field::Reporter => issue.reporter.name.clone(),
            Field::Priority => issue.priority.clone(),
            Field::Sprint => issue.sprint.shown().to_string(),
            Field::Points => issue.points.map(|points| points.to_string()).unwrap_or_default(),
            Field::Labels => issue.labels.join(", "),
            Field::Components => issue.components.join(", "),
            Field::Versions => issue.versions.join(", "),
            Field::Parent => issue.parent.clone(),
            Field::Created => issue.created.clone(),
            Field::Updated => issue.updated.clone(),
        }
    }
}

/// Jira's id for the field a usual details row shows, when the row is set the general way, by `:set`:
/// the reporter, the parent, and whichever of the site's story points fields the issue has.
pub fn field_id(field: Field, ids: &FieldIds, detail: Option<&Detail>) -> Option<String> {
    let has = |id: &&String| detail.is_some_and(|detail| detail.meta.iter().any(|meta| meta.id == **id));
    match field {
        Field::Reporter => Some("reporter".to_string()),
        Field::Parent => Some("parent".to_string()),
        Field::Points => ids.points.iter().find(has).or(ids.points.first()).cloned(),
        _ => None,
    }
}

pub const TITLE_H: f64 = 80.0;
pub const FIELD_H: f64 = 26.0;
/// The heading over the description, and over the comments.
pub const SECTION_H: f64 = 44.0;
pub const AUTHOR_H: f64 = 34.0;
pub const COMPOSE_H: f64 = 54.0;
/// Where an issue's text starts, and a comment's under its author.
pub const TEXT_X: f64 = PAD + 16.0;
pub const COMMENT_X: f64 = TEXT_X + 26.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IssueRow {
    Title,
    Field(Field),
    /// One of the other fields Jira lets be set, by its place among them.
    Extra(usize),
    /// The description's heading, and the comments'.
    Description,
    Comments,
    /// A line of text, by whose it is: the description's are block 0, and comment c's are block c + 1.
    Text(usize, usize),
    /// Stands in for a description there isn't.
    Empty,
    /// Who wrote comment c, and when.
    Author(usize),
    /// A comment you've written and not sent yet: its heading, and its lines.
    Draft(usize),
    DraftLine(usize, usize),
    /// Where a new comment starts.
    Compose,
}

/// An open issue, laid out: its rows, and the line of text each one shows, if it shows one.
#[derive(Default)]
pub struct Laid {
    pub rows: Rows<IssueRow>,
    pub lines: Vec<Option<Line>>,
}

impl Laid {
    fn push(&mut self, row: IssueRow, h: f64) {
        self.rows.push(row, h);
        self.lines.push(None);
    }

    /// Adds lines of text. Lines written as one piece, like a table's, are one unit, and the cursor skips
    /// the blank lines between blocks.
    fn push_lines(&mut self, lines: Vec<Line>, row: impl Fn(usize) -> IssueRow) {
        let mut piece: Option<(usize, (usize, usize))> = None;
        for (l, line) in lines.into_iter().enumerate() {
            let at = self.rows.rows.len();
            // A line that shows nothing is the gap between two blocks.
            let gap = line.spans.is_empty() && line.image.is_none() && line.edges.is_none() && !line.rule;
            piece = match (line.src.filter(|_| !gap), piece) {
                (Some(src), Some((first, same))) if src == same => Some((first, same)),
                (Some(src), _) => Some((at, src)),
                (None, _) => None,
            };
            self.rows.push_in(row(l), line.height(), piece.map(|(first, _)| first));
            self.lines.push(Some(line));
        }
    }
}

/// What an open issue's layout depends on besides the issue.
pub struct Fit<'a> {
    /// How wide the screen is.
    pub width: f64,
    pub measure: markdown::Measure<'a>,
    /// The headings and comments folded away: `Description`, `Comments` or an `Author`.
    pub folds: &'a BTreeSet<IssueRow>,
    /// The <details> that are open, by block and which of the block's it is.
    pub details: &'a BTreeSet<(usize, usize)>,
}

/// An open issue's rows: its title and details, its description, its comments, then the comments you've
/// drafted. Without `detail`, which is still loading, only the title and details show.
pub fn issue(detail: Option<&Detail>, drafts: &[String], fit: &Fit) -> Laid {
    let mut laid = Laid::default();
    laid.push(IssueRow::Title, TITLE_H);
    for field in FIELDS {
        laid.push(IssueRow::Field(field), FIELD_H);
    }
    let Some(detail) = detail else { return laid };
    for extra in 0..detail.extras().len() {
        laid.push(IssueRow::Extra(extra), FIELD_H);
    }
    let text = |block: usize, text: &str, x: f64| markdown::lines(text, fit.width - x - PAD, &|nth| fit.details.contains(&(block, nth)), fit.measure);
    laid.push(IssueRow::Description, SECTION_H);
    if !fit.folds.contains(&IssueRow::Description) {
        match detail.description.trim() {
            "" => laid.push(IssueRow::Empty, ITEM_H),
            description => laid.push_lines(text(0, description, TEXT_X), |l| IssueRow::Text(0, l)),
        }
    }
    laid.push(IssueRow::Comments, SECTION_H);
    if !fit.folds.contains(&IssueRow::Comments) {
        for (c, comment) in detail.comments.iter().enumerate() {
            laid.push(IssueRow::Author(c), AUTHOR_H);
            if !fit.folds.contains(&IssueRow::Author(c)) {
                laid.push_lines(text(c + 1, &comment.body, COMMENT_X), |l| IssueRow::Text(c + 1, l));
            }
        }
        for (d, draft) in drafts.iter().enumerate() {
            laid.push(IssueRow::Draft(d), AUTHOR_H);
            laid.push_lines(markdown::lines(draft, fit.width - COMMENT_X - PAD, &|_| true, fit.measure), |l| IssueRow::DraftLine(d, l));
        }
        laid.push(IssueRow::Compose, COMPOSE_H);
    }
    laid
}

/// The heading or comment that folding row `row` folds: itself, or what its text is under.
pub fn fold_of(row: IssueRow) -> Option<IssueRow> {
    match row {
        IssueRow::Description | IssueRow::Comments | IssueRow::Author(_) => Some(row),
        IssueRow::Text(0, _) | IssueRow::Empty => Some(IssueRow::Description),
        IssueRow::Text(block, _) => Some(IssueRow::Author(block - 1)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::issue as an_issue;
    use crate::model::{Category, Comment};

    fn sample() -> (Vec<String>, BTreeMap<String, Issue>, Vec<Group>) {
        let issues = [an_issue("A-1", "To Do", Category::Todo), an_issue("A-2", "Done", Category::Done), an_issue("A-3", "To Do", Category::Todo)];
        let group = |status: &str| Group { key: status.into(), title: status.into(), ..Group::default() };
        let keys = vec!["A-2".to_string(), "A-1".to_string(), "A-3".to_string()];
        (keys, issues.into_iter().map(|i| (i.key.clone(), i)).collect(), vec![group("To Do"), group("In Progress"), group("Done")])
    }

    #[test]
    fn a_list_groups_issues_in_jiras_order_and_leaves_out_empty_groups() {
        let (keys, issues, groups) = sample();
        let found = Found { view: 2, title: "Mine", grouping: Grouping::Status, groups: &groups, keys: &keys, issues: &issues, fits: &|_| true };
        let (rows, titles) = list(&found, &BTreeSet::new());
        use ListRow::{Group as G, Item};
        assert_eq!(rows.rows, [G(0), Item(2, 1), Item(2, 2), G(1), Item(2, 0)]);
        let shown: Vec<(&str, usize)> = titles.iter().map(|h| (h.group.title.as_str(), h.count)).collect();
        assert_eq!(shown, [("To Do", 2), ("Done", 1)]);
        assert_eq!((heading_over(&rows.rows, 2), heading_over(&rows.rows, 3), heading_over(&rows.rows, 4)), (Some(0), Some(1), Some(1)));
        assert_eq!((group_rows(&rows.rows, 0), group_rows(&rows.rows, 1)), (Some((0, 2)), Some((3, 4))));
        let ungrouped = Found { grouping: Grouping::None, groups: &[Group::default()], ..found };
        assert_eq!(list(&ungrouped, &BTreeSet::new()).0.rows, [Item(2, 0), Item(2, 1), Item(2, 2)], "no headings, just Jira's order");
    }

    #[test]
    fn folds_and_filters_hide_rows_and_empty_sprints_still_show() {
        let (keys, mut issues, groups) = sample();
        issues.get_mut("A-1").unwrap().sprint = crate::model::Sprint { id: 4, name: "Sprint 4".into(), board: 7 };
        let found = Found { view: 0, title: "Mine", grouping: Grouping::Status, groups: &groups, keys: &keys, issues: &issues, fits: &|_| true };
        use ListRow::{Group as G, Item};
        let (rows, titles) = list(&found, &BTreeSet::from([fold_name("Mine", "To Do")]));
        assert_eq!(rows.rows, [G(0), G(1), Item(0, 0)]);
        assert_eq!(titles[0].count, 2, "a folded heading still counts");
        let only = Found { fits: &|issue| issue.key == "A-3", ..found };
        assert_eq!(list(&only, &BTreeSet::new()).0.rows, [G(0), Item(0, 2)]);
        let sprint = |key: &str, title: &str| Group { key: key.into(), title: title.into(), ..Group::default() };
        let sprints = [sprint("4", "Sprint 4"), sprint("5", "Sprint 5"), sprint("", "No sprint")];
        let by_sprint = Found { grouping: Grouping::Sprint, groups: &sprints, keys: &keys, issues: &issues, ..found };
        assert_eq!(list(&by_sprint, &BTreeSet::new()).0.rows, [G(0), Item(0, 1), G(1), G(2), Item(0, 0), Item(0, 2)]);
    }

    #[test]
    fn a_cursor_and_selection_stay_on_their_issues_when_rows_change() {
        // A-9 arrived ahead of the cursor's A-2, which was on row 1 with the selection's other end on A-3.
        let keys = [None, Some("A-9"), Some("A-2"), Some("A-3")];
        assert_eq!(replaced(&keys, "A-2", Some("A-3"), 1), (2, Some(3)));
        assert_eq!(replaced(&keys, "A-2", None, 1), (2, None));
        assert_eq!(replaced(&keys, "A-2", Some("A-7"), 1), (2, None), "a selection whose other end is gone is dropped");
        assert_eq!(replaced(&keys, "A-7", Some("A-3"), 1), (1, None), "a cursor whose issue is gone stays near");
        assert_eq!(replaced(&keys[..1], "A-7", None, 5), (0, None));
    }

    #[test]
    fn a_board_has_a_column_for_every_group_with_cards_or_not() {
        let (keys, issues, groups) = sample();
        let found = Found { view: 0, title: "Mine", grouping: Grouping::Status, groups: &groups, keys: &keys, issues: &issues, fits: &|_| true };
        let columns = board(&found);
        let shown: Vec<(&str, &[usize])> = columns.iter().map(|c| (c.group.title.as_str(), c.cards.as_slice())).collect();
        assert_eq!(shown, [("To Do", &[1, 2][..]), ("In Progress", &[][..]), ("Done", &[0][..])]);
        let w = column_w(1000.0, 3);
        assert_eq!(card_at(&columns, w, column_x(2, w) + 5.0, card_y(0) + 5.0), Some((2, 0)));
        assert_eq!(card_at(&columns, w, column_x(0, w) + 5.0, card_y(1) + CARD_H - 1.0), Some((0, 1)));
        assert_eq!(card_at(&columns, w, column_x(1, w) + 5.0, card_y(0) + 5.0), None, "an empty column");
        assert_eq!(column_at(3, w, column_x(1, w) + 5.0), Some(1), "but still somewhere to drop");
        assert_eq!(column_at(3, w, column_x(1, w) - 2.0), None, "between columns");
        let head = BOARD_TOP + 10.0;
        assert_eq!((new_at(3, w, column_x(1, w) + w - 5.0, head), new_at(3, w, column_x(1, w) + 5.0, head), new_at(3, w, column_x(1, w) + w - 5.0, card_y(0) + 5.0)), (Some(1), None, None));
        assert_eq!(column_w(500.0, 4), 220.0, "columns stay wide enough to read");
    }

    #[test]
    fn an_issue_shows_its_details_then_its_text_and_comments() {
        let comment = |body: &str| Comment { body: body.into(), ..Comment::default() };
        let detail = Detail { description: "First.\n\nSecond.".into(), comments: vec![comment("One"), comment("Two")], ..Detail::default() };
        let (folds, details) = (BTreeSet::from([IssueRow::Author(0)]), BTreeSet::new());
        let fit = Fit { width: 800.0, measure: &|_, _, _| 7.0, folds: &folds, details: &details };
        let laid = issue(Some(&detail), &["Mine".to_string()], &fit);
        use IssueRow::*;
        let after: Vec<IssueRow> = laid.rows.rows[1 + FIELDS.len()..].to_vec();
        assert_eq!(after, [Description, Text(0, 0), Text(0, 1), Text(0, 2), Comments, Author(0), Author(1), Text(2, 0), Draft(0), DraftLine(0, 0), Compose]);
        let blank = 1 + FIELDS.len() + 2;
        assert!(!laid.rows.lands(blank) && laid.rows.lands(blank + 1), "the cursor skips the gap between paragraphs");
        assert_eq!(laid.lines.len(), laid.rows.rows.len());
        assert_eq!(issue(None, &[], &fit).rows.rows.len(), 1 + FIELDS.len(), "an issue still loading shows what its row had");
        assert_eq!((fold_of(Text(2, 0)), fold_of(Text(0, 1)), fold_of(Title)), (Some(Author(1)), Some(Description), None));
    }
}
