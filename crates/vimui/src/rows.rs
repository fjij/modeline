//! Rows stacked top to bottom, and what moves through them: a cursor, motions and search. Pure.

use std::ops::RangeInclusive;

pub const LINE_H: f64 = 18.0;
/// Padding inside a comment box, and the space above and below it.
pub const BOX_PAD: f64 = 12.0;
pub const BOX_GAP: f64 = 6.0;

/// Rows stacked top to bottom.
pub struct Rows<R> {
    pub rows: Vec<R>,
    pub tops: Vec<f64>,
    pub heights: Vec<f64>,
    pub height: f64,
    /// For each row, the row the cursor rests on when it's on it: itself, or the first row of the written
    /// line, table or code block it's part of. None for rows the cursor skips, like blank lines in a comment.
    pub units: Vec<Option<usize>>,
}

impl<R> Default for Rows<R> {
    fn default() -> Self {
        Rows::new(0.0)
    }
}

impl<R> Rows<R> {
    pub fn new(top: f64) -> Self {
        Rows { rows: Vec::new(), tops: Vec::new(), heights: Vec::new(), height: top, units: Vec::new() }
    }

    pub fn push(&mut self, row: R, h: f64) {
        self.push_in(row, h, Some(self.rows.len()));
    }

    /// Adds a row that's part of the unit starting at row `unit`, or of none.
    pub fn push_in(&mut self, row: R, h: f64, unit: Option<usize>) {
        self.rows.push(row);
        self.tops.push(self.height);
        self.heights.push(h);
        self.height += h;
        self.units.push(unit);
    }

    /// The rows the cursor covers when it's on row `i`: its whole unit.
    pub fn unit(&self, i: usize) -> RangeInclusive<usize> {
        let Some(start) = self.units.get(i).copied().flatten() else { return i..=i };
        let end = (start..self.rows.len()).take_while(|&j| self.units[j] == Some(start)).last().unwrap_or(start);
        start..=end
    }

    /// Where the cursor rests to be on row `i`: the start of its unit, or for a row it skips, the nearest
    /// row above that it doesn't.
    pub fn land(&self, i: usize) -> usize {
        let i = i.min(self.rows.len().saturating_sub(1));
        (0..=i).rev().find_map(|j| self.units.get(j).copied().flatten()).unwrap_or(i)
    }

    /// Whether the cursor can rest on row `i`.
    pub fn lands(&self, i: usize) -> bool {
        self.units.get(i) == Some(&Some(i))
    }

    pub fn h(&self, i: usize) -> f64 {
        self.heights[i]
    }

    /// The first row whose bottom is below `y`.
    pub fn first_below(&self, y: f64) -> usize {
        self.tops.partition_point(|&top| top <= y).saturating_sub(1)
    }
}

/// A cursor over a screen's rows, with visual mode's other end and the scroll offset.
#[derive(Default)]
pub struct Cursor {
    pub row: usize,
    pub anchor: Option<usize>,
    pub scroll: f64,
}

impl Cursor {
    pub fn range(&self) -> RangeInclusive<usize> {
        let a = self.anchor.unwrap_or(self.row);
        a.min(self.row)..=a.max(self.row)
    }
}

/// The motions every screen of rows has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    Down,
    Up,
    Top,
    Bottom,
    HalfDown,
    HalfUp,
    PageDown,
    PageUp,
}

/// Scrolls just enough to bring the cursor's row into view, keeping `margin` around it.
/// The top `inset` of the screen is covered by a header.
pub fn reveal<R>(rows: &Rows<R>, at: &mut Cursor, inset: f64, view_h: f64, margin: f64) {
    let Some(&top) = rows.tops.get(at.row) else { return };
    let bottom = top + rows.h(at.row);
    if top - margin < at.scroll + inset || bottom - top > view_h - inset - 2.0 * margin {
        at.scroll = top - margin - inset;
    } else if bottom + margin > at.scroll + view_h {
        at.scroll = bottom + margin - view_h;
    }
    at.scroll = at.scroll.clamp(0.0, (rows.height - view_h).max(0.0));
}

/// Scrolls so the cursor's row sits in the middle of the part of the screen under the header, like vim's zz.
pub fn center<R>(rows: &Rows<R>, at: &mut Cursor, inset: f64, view_h: f64) {
    let Some(&top) = rows.tops.get(at.row) else { return };
    let mid = top + rows.h(at.row) / 2.0;
    at.scroll = (mid - (inset + view_h) / 2.0).clamp(0.0, (rows.height - view_h).max(0.0));
}

/// A count in at most four characters or so: 950, 1.1k, 12k, 1.2M.
pub fn short(n: u64) -> String {
    let (value, unit) = match n {
        0..=999 => return n.to_string(),
        1_000..=999_999 => (n as f64 / 1e3, "k"),
        _ => (n as f64 / 1e6, "M"),
    };
    let digits = if value < 9.95 { 1 } else { 0 };
    format!("{:.*}", digits, value).trim_end_matches(".0").to_string() + unit
}

/// Text as it's shown: tabs as four spaces, without carriage returns.
pub fn expand(text: &str) -> String {
    text.replace('\t', "    ").replace('\r', "")
}

/// Splits text into lines of at most `cols` characters, breaking at a space when one is near the end.
pub fn wrap(text: &str, cols: usize) -> Vec<String> {
    let cols = cols.max(8);
    let mut out = Vec::new();
    for line in expand(text).split('\n') {
        let chars: Vec<char> = line.chars().collect();
        if chars.is_empty() {
            out.push(String::new());
        }
        let mut start = 0;
        while start < chars.len() {
            let mut end = (start + cols).min(chars.len());
            if end < chars.len() {
                if let Some(space) = chars[start..end].iter().rposition(|&c| c == ' ').filter(|&p| p > cols / 2) {
                    end = start + space + 1;
                }
            }
            out.push(chars[start..end].iter().collect());
            start = end;
        }
    }
    out
}

/// Where a motion takes the cursor, keeping to rows that `ok` accepts. `page` is the screen height.
/// A count repeats a motion, except that top and bottom go to the nth row, like vim's 3G.
pub fn motion<R: Copy>(rows: &Rows<R>, cursor: usize, motion: Motion, count: Option<usize>, page: f64, ok: &dyn Fn(R) -> bool) -> Option<usize> {
    let n = count.unwrap_or(1);
    // The cursor rests on the first row of each unit.
    let all: Vec<usize> = (0..rows.rows.len()).filter(|&i| ok(rows.rows[i]) && rows.lands(i)).collect();
    let step = |from: usize, forward: bool| match forward {
        true => all.get(all.partition_point(|&i| i <= from)).copied(),
        false => all.partition_point(|&i| i < from).checked_sub(1).map(|k| all[k]),
    };
    let repeat = |forward| (0..n).fold(cursor, |c, _| step(c, forward).unwrap_or(c));
    let nearest = |y: f64| {
        let i = rows.first_below(y.clamp(0.0, rows.height));
        let after = all.partition_point(|&r| r < i);
        all.get(after).or(all.last()).copied()
    };
    match motion {
        Motion::Down => Some(repeat(true)),
        Motion::Up => Some(repeat(false)),
        Motion::Top => count.map_or(all.first(), |k| all.get(k - 1).or(all.last())).copied(),
        Motion::Bottom => count.map_or(all.last(), |k| all.get(k - 1).or(all.last())).copied(),
        Motion::HalfDown => nearest(rows.tops.get(cursor)? + page / 2.0 * n as f64),
        Motion::HalfUp => nearest(rows.tops.get(cursor)? - page / 2.0 * n as f64),
        Motion::PageDown => nearest(rows.tops.get(cursor)? + page * n as f64),
        Motion::PageUp => nearest(rows.tops.get(cursor)? - page * n as f64),
    }
}

/// The next row after `from` (or before it, going back) whose text contains `query`, ignoring case.
/// It wraps around the end, and comes back to `from` itself last.
pub fn search(texts: &[String], from: usize, query: &str, forward: bool) -> Option<usize> {
    let n = texts.len();
    (1..=n).map(|k| if forward { (from + k) % n } else { (from + n - k % n) % n }).find(|&i| !matches(&texts[i], query).is_empty())
}

/// Where `query` appears in `text`, ignoring case, as byte ranges that don't overlap.
pub fn matches(text: &str, query: &str) -> Vec<std::ops::Range<usize>> {
    let same = |a: char, b: char| a.to_lowercase().eq(b.to_lowercase());
    let mut found = Vec::new();
    let mut from = 0;
    for (start, _) in text.char_indices() {
        if start < from || query.is_empty() {
            continue;
        }
        let mut rest = text[start..].char_indices();
        let matched = query.chars().all(|q| rest.next().is_some_and(|(_, c)| same(c, q)));
        if matched {
            from = rest.next().map_or(text.len(), |(i, _)| start + i);
            found.push(start..from);
        }
    }
    found
}

/// The next row after `from` (or before it, going back) that `want` picks.
pub fn find<R: Copy>(rows: &[R], from: usize, forward: bool, want: impl Fn(R) -> bool) -> Option<usize> {
    if forward {
        (from + 1..rows.len()).find(|&i| want(rows[i]))
    } else {
        (0..from.min(rows.len())).rev().find(|&i| want(rows[i]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_wraps_both_ways() {
        let texts: Vec<String> = ["a Bug", "", "bug two", "x"].map(String::from).to_vec();
        assert_eq!(search(&texts, 0, "bug", true), Some(2));
        assert_eq!(search(&texts, 2, "bug", true), Some(0), "wraps");
        assert_eq!(search(&texts, 0, "bug", false), Some(2), "wraps back");
        assert_eq!(search(&texts, 0, "a bug", true), Some(0), "the start comes last");
        assert_eq!(search(&texts, 0, "nope", true), None);
        assert_eq!(matches("aXa xa", "xa"), [1..3, 4..6]);
    }

    #[test]
    fn short_counts() {
        let cases = [(999, "999"), (1000, "1k"), (1100, "1.1k"), (1960, "2k"), (9960, "10k"), (12_345, "12k"), (1_234_567, "1.2M")];
        for (n, want) in cases {
            assert_eq!(short(n), want, "{n}");
        }
    }

    #[test]
    fn wraps_at_spaces_or_hard() {
        assert_eq!(wrap("aaaa bbbb cc", 10), ["aaaa bbbb ", "cc"]);
        assert_eq!(wrap("abcdefghijkl", 8), ["abcdefgh", "ijkl"]);
        assert_eq!(wrap("a\n\nb", 8), ["a", "", "b"]);
    }
}
