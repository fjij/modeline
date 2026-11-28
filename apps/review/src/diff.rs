//! Parses the unified diff GitHub gives for each file into hunks and numbered lines.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Context,
    Add,
    Remove,
}

/// Which version of the file a line belongs to, as GitHub names it in review comments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Side {
    #[serde(rename = "LEFT")]
    Left,
    #[serde(rename = "RIGHT")]
    Right,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub kind: Kind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
    /// Each character's syntax token, once highlighted.
    #[serde(skip)]
    pub tokens: Vec<crate::syntax::Token>,
    /// Shown from the whole file around the diff, so not part of it: GitHub takes no comments here.
    #[serde(default)]
    pub expanded: bool,
}

impl Line {
    /// Where a comment on this line attaches: removed lines on the old side, the rest on the new.
    pub fn anchor(&self) -> (Side, u32) {
        match (self.kind, self.old, self.new) {
            (Kind::Remove, Some(old), _) => (Side::Left, old),
            (_, _, Some(new)) => (Side::Right, new),
            (_, old, _) => (Side::Left, old.unwrap_or(0)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hunk {
    pub header: String,
    pub lines: Vec<Line>,
}

pub fn parse(patch: &str) -> Vec<Hunk> {
    let mut hunks: Vec<Hunk> = Vec::new();
    let (mut old, mut new) = (0, 0);
    for text in patch.lines() {
        if let Some((o, n)) = hunk_start(text) {
            (old, new) = (o, n);
            hunks.push(Hunk { header: text.to_string(), lines: Vec::new() });
            continue;
        }
        let Some(hunk) = hunks.last_mut() else { continue };
        let (kind, rest) = match text.chars().next() {
            Some('+') => (Kind::Add, &text[1..]),
            Some('-') => (Kind::Remove, &text[1..]),
            Some(' ') => (Kind::Context, &text[1..]),
            // "\ No newline at end of file"
            Some('\\') => continue,
            _ => (Kind::Context, text),
        };
        let line = Line {
            kind,
            old: (kind != Kind::Add).then_some(old),
            new: (kind != Kind::Remove).then_some(new),
            text: rest.to_string(),
            tokens: Vec::new(),
            expanded: false,
        };
        old += u32::from(kind != Kind::Add);
        new += u32::from(kind != Kind::Remove);
        hunk.lines.push(line);
    }
    hunks
}

/// The first old and new line numbers of a "@@ -a,b +c,d @@" header.
fn hunk_start(text: &str) -> Option<(u32, u32)> {
    let r = Range::parse(text)?;
    Some((r.old, r.new))
}

/// What a hunk header says: where the hunk starts on each side, how many lines it has there, and the text after
/// it, usually the enclosing function.
struct Range {
    old: u32,
    old_n: u32,
    new: u32,
    new_n: u32,
    section: String,
}

impl Range {
    fn parse(header: &str) -> Option<Range> {
        let rest = header.strip_prefix("@@ ")?;
        let (ranges, section) = rest.split_once(" @@").unwrap_or((rest, ""));
        let mut parts = ranges.split(' ');
        let side = |part: Option<&str>, sign: char| -> Option<(u32, u32)> {
            let mut nums = part?.strip_prefix(sign)?.split(',');
            let start = nums.next()?.parse().ok()?;
            Some((start, nums.next().map_or(Some(1), |n| n.parse().ok())?))
        };
        let (old, old_n) = side(parts.next(), '-')?;
        let (new, new_n) = side(parts.next(), '+')?;
        Some(Range { old, old_n, new, new_n, section: section.to_string() })
    }

    fn header(&self) -> String {
        format!("@@ -{},{} +{},{} @@{}", self.old, self.old_n, self.new, self.new_n, self.section)
    }

    /// The new side's line after the hunk.
    fn new_end(&self) -> u32 {
        self.new + self.new_n
    }
}

/// How many lines of the file are hidden above hunk `h`, between it and the hunk before.
pub fn hidden_above(hunks: &[Hunk], h: usize) -> u32 {
    let Some(this) = Range::parse(&hunks[h].header) else { return 0 };
    let above = match h {
        0 => 1,
        _ => Range::parse(&hunks[h - 1].header).map_or(this.new, |r| r.new_end()),
    };
    this.new.saturating_sub(above)
}

/// How many lines of a `total`-line file are hidden below the last hunk.
pub fn hidden_below(hunks: &[Hunk], total: u32) -> u32 {
    let end = hunks.last().and_then(|h| Range::parse(&h.header)).map_or(1, |r| r.new_end());
    (total + 1).saturating_sub(end)
}

/// Shows up to `count` more lines of the file, `file` being its lines at the PR's head: just above hunk `h`, or
/// just below the last hunk when `h` is past the end. Hunks that come to touch become one, like on GitHub.
pub fn expand(hunks: &mut Vec<Hunk>, file: &[String], h: usize, count: u32) {
    let line = |new: u32, offset: i64| Line {
        kind: Kind::Context,
        old: Some((new as i64 + offset) as u32),
        new: Some(new),
        text: file.get(new as usize - 1).cloned().unwrap_or_default(),
        tokens: Vec::new(),
        expanded: true,
    };
    if h >= hunks.len() {
        let total = file.len() as u32;
        let Some(last) = hunks.last_mut() else { return };
        let Some(mut r) = Range::parse(&last.header) else { return };
        let k = count.min(hidden_below(std::slice::from_ref(last), total));
        let offset = (r.old + r.old_n) as i64 - r.new_end() as i64;
        last.lines.extend((r.new_end()..r.new_end() + k).map(|n| line(n, offset)));
        (r.old_n, r.new_n) = (r.old_n + k, r.new_n + k);
        last.header = r.header();
        return;
    }
    let k = count.min(hidden_above(hunks, h));
    let Some(mut r) = Range::parse(&hunks[h].header) else { return };
    let offset = r.old as i64 - r.new as i64;
    let above: Vec<Line> = (r.new - k..r.new).map(|n| line(n, offset)).collect();
    hunks[h].lines.splice(0..0, above);
    (r.old, r.new, r.old_n, r.new_n) = (r.old - k, r.new - k, r.old_n + k, r.new_n + k);
    hunks[h].header = r.header();
    if h > 0 && hidden_above(hunks, h) == 0 {
        let joined = hunks.remove(h);
        let before = &mut hunks[h - 1];
        if let Some(mut b) = Range::parse(&before.header) {
            (b.old_n, b.new_n) = (b.old_n + r.old_n, b.new_n + r.new_n);
            before.header = b.header();
        }
        before.lines.extend(joined.lines);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_lines_on_both_sides() {
        let hunks = parse("@@ -1,3 +1,3 @@ fn main\n a\n-b\n+c\n d\n\\ No newline at end of file\n@@ -10 +10,2 @@\n x\n+y");
        assert_eq!(hunks.len(), 2);
        let nums: Vec<_> = hunks[0].lines.iter().map(|l| (l.old, l.new)).collect();
        assert_eq!(nums, [(Some(1), Some(1)), (Some(2), None), (None, Some(2)), (Some(3), Some(3))]);
        assert_eq!(hunks[1].lines[1].anchor(), (Side::Right, 11));
        assert_eq!(hunks[0].lines[1].anchor(), (Side::Left, 2));
    }

    #[test]
    fn expands_around_hunks_and_joins_them() {
        let file: Vec<String> = (1..=12).map(|n| format!("n{n}")).collect();
        // New lines 2-3, then 8-9. The first hunk drops a line, so old numbers run one ahead after it.
        let mut hunks = parse("@@ -2,3 +2,2 @@ f\n n2\n-o3\n-o4\n+n3\n@@ -9,2 +8,2 @@ g\n n8\n n9");
        assert_eq!((hidden_above(&hunks, 0), hidden_above(&hunks, 1), hidden_below(&hunks, 12)), (1, 4, 3));
        expand(&mut hunks, &file, 1, 3);
        assert_eq!(hunks[1].header, "@@ -6,5 +5,5 @@ g");
        let first = &hunks[1].lines[0];
        assert_eq!((first.old, first.new, first.text.as_str(), first.expanded), (Some(6), Some(5), "n5", true));
        expand(&mut hunks, &file, 1, 20);
        assert_eq!(hunks.len(), 1, "the gap closed");
        assert_eq!(hunks[0].header, "@@ -2,9 +2,8 @@ f");
        expand(&mut hunks, &file, 1, 2);
        assert_eq!(hunks[0].lines.last().map(|l| (l.old, l.new)), Some((Some(12), Some(11))));
        assert_eq!(hidden_below(&hunks, 12), 1);
    }
}
