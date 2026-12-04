//! The strip of tabs across the top of a screen: the tabs, a button that adds one, and the showing tab's
//! filter text at the right. Laid out, drawn, and moved by the mouse the same way in every app; what a tab
//! holds, and what a click on the button or the filter does, is the app's.

use web_sys::CanvasRenderingContext2d as Ctx;

use crate::draw::*;
use crate::markdown::{Measure, Style};

/// How tall the strip is.
pub const TABS_H: f64 = 44.0;
/// The room the filter text has at the right of the strip: this wide, or this share of a narrow screen. It's
/// the same whatever the text says, so the tabs don't start or stop scrolling as the showing tab changes.
const FILTER_W: f64 = 360.0;
const FILTER_SHARE: f64 = 0.35;

/// How wide the filter text's room is on a screen `width` wide.
pub fn filter_room(width: f64) -> f64 {
    FILTER_W.min(width * FILTER_SHARE)
}
/// How close to an end of the tabs a dragged one scrolls them, and how far each frame.
const DRAG_EDGE: f64 = 36.0;
const DRAG_SCROLL: f64 = 10.0;

/// Space inside a tab, on each side of its label, and between tabs.
const TAB_PAD: f64 = 18.0;
const TAB_GAP: f64 = 4.0;
/// The narrowest and widest a tab gets: a short title has room around it, and a longer one is cut short.
const MIN_TAB_W: f64 = 160.0;
const MAX_TAB_W: f64 = 360.0;
/// The button after the tabs that adds a tab, and the ones at their ends that scroll them.
pub const PLUS_W: f64 = 28.0;
pub const SCROLL_W: f64 = 24.0;

/// How wide each tab is: as wide as its label, which `measure` sizes in bold, within the narrowest and widest.
pub fn tab_widths(labels: &[String], measure: Measure) -> Vec<f64> {
    let wide = |label: &String| label.chars().map(|c| measure(Style::Bold, 1.0, c)).sum::<f64>() + 2.0 * TAB_PAD;
    labels.iter().map(|label| wide(label).clamp(MIN_TAB_W, MAX_TAB_W)).collect()
}

/// The strip of tabs, laid out: the tabs, then the button that adds a tab, with the showing tab's filter text at
/// the right. Tabs that don't fit in the room the filter text leaves scroll sideways, between two arrows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabBar {
    /// Each tab's left edge along the row of tabs, before any scrolling, and its width.
    pub spans: Vec<(f64, f64)>,
    /// Where on screen the row of tabs shows: from `left`, for `room`.
    pub left: f64,
    pub room: f64,
    /// Whether the tabs are wider than their room, and how far they're scrolled.
    pub scrolls: bool,
    pub scroll: f64,
}

/// What's at a place on the strip of tabs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Strip {
    Tab(usize),
    /// The button that adds a tab.
    Plus,
    /// The arrows that scroll the tabs back and forward, when there are more that way.
    Back,
    Forward,
    /// The showing tab's filter text, at the right.
    Filter,
    /// Nothing.
    Gap,
}

impl TabBar {
    /// Lays out tabs of `widths` on a screen `width` wide, leaving `filter` of it for the filter text, scrolled by
    /// `scroll` or as near as can be.
    pub fn new(widths: &[f64], width: f64, filter: f64, scroll: f64) -> TabBar {
        let mut x = 0.0;
        let span = |w: &f64| {
            x += w + TAB_GAP;
            (x - w - TAB_GAP, *w)
        };
        let spans: Vec<(f64, f64)> = widths.iter().map(span).collect();
        let total = spans.last().map_or(0.0, |(x, w)| x + w);
        // The first tab's box starts where the page's content does, so its fill stands clear of the edge.
        let start = PAD;
        let space = width - start - TAB_GAP - PLUS_W - 2.0 * PAD - filter;
        match total <= space {
            true => TabBar { spans, left: start, room: total, scrolls: false, scroll: 0.0 },
            false => {
                let room = (space - 2.0 * SCROLL_W).max(SCROLL_W);
                TabBar { spans, left: start + SCROLL_W, room, scrolls: true, scroll: scroll.clamp(0.0, (total - room).max(0.0)) }
            }
        }
    }

    /// Where tab `k` is on screen.
    pub fn x(&self, k: usize) -> f64 {
        self.left + self.spans[k].0 - self.scroll
    }

    /// Where the button that adds a tab starts: after the tabs, or after the arrow that ends them.
    pub fn plus_x(&self) -> f64 {
        self.left + self.room + TAB_GAP + if self.scrolls { SCROLL_W } else { 0.0 }
    }

    /// Whether there are tabs out of sight to the left, and to the right.
    pub fn more(&self) -> (bool, bool) {
        let total = self.spans.last().map_or(0.0, |(x, w)| x + w);
        (self.scrolls && self.scroll > 0.5, self.scrolls && self.scroll + self.room < total - 0.5)
    }

    /// How far the tabs are scrolled once tab `k` is all in view, having moved as little as that takes.
    pub fn showing(&self, k: usize) -> f64 {
        let Some(&(x, w)) = self.spans.get(k) else { return self.scroll };
        self.scroll.min(x).max(x + w - self.room)
    }

    /// What's at a place on the screen, if it's on the strip.
    pub fn at(&self, x: f64, y: f64) -> Option<Strip> {
        let (back, forward) = self.more();
        let plus = self.plus_x();
        let within = self.left <= x && x < self.left + self.room;
        let tab = (0..self.spans.len()).find(|&k| within && self.x(k) <= x && x < self.x(k) + self.spans[k].1);
        let on = match tab {
            Some(k) => Strip::Tab(k),
            None if back && self.left - SCROLL_W <= x && x < self.left => Strip::Back,
            None if forward && self.left + self.room <= x && x < self.left + self.room + SCROLL_W => Strip::Forward,
            None if plus <= x && x < plus + PLUS_W => Strip::Plus,
            None if x >= plus + PLUS_W => Strip::Filter,
            None => Strip::Gap,
        };
        (y < TABS_H).then_some(on)
    }

    /// Where tab `dragged` would land if let go at `x` on screen: its place among the tabs, counting from 0.
    pub fn slot(&self, dragged: usize, x: f64) -> usize {
        (0..self.spans.len()).filter(|&k| k != dragged && self.x(k) + self.spans[k].1 / 2.0 < x).count()
    }

    /// Where on screen the mark goes for a tab landing in place `slot`: the gap before the tab that's there
    /// now, with tab `dragged` out of the way.
    pub fn slot_x(&self, dragged: usize, slot: usize) -> f64 {
        let others: Vec<usize> = (0..self.spans.len()).filter(|&k| k != dragged).collect();
        match others.get(slot) {
            Some(&k) => self.x(k) - TAB_GAP / 2.0,
            None => others.last().map_or(self.left, |&k| self.x(k) + self.spans[k].1 + TAB_GAP / 2.0),
        }
    }
}

/// A tab picked up with the mouse, to move along the strip.
#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    pub tab: usize,
    /// Where across the screen the mouse went down, and where it is now.
    down: f64,
    now: f64,
    /// How far into the tab the mouse took hold of it.
    grab: f64,
    /// Whether it has moved far enough to mean it.
    moved: bool,
}

/// The strip as an app holds it: where everything sits, what the mouse is over, and a tab it has picked up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tabs {
    pub bar: TabBar,
    /// What on the strip the mouse is over, if a click there acts.
    pub hover: Option<Strip>,
    /// When the mouse came onto the filter text, while it's on it: a filter too long for its room goes round.
    on_filter: Option<f64>,
    pub drag: Option<Drag>,
    /// What the strip was last laid out with: each tab's width, the screen's, and the filter text's.
    widths: Vec<f64>,
    width: f64,
    filter: f64,
}

impl Tabs {
    /// Lays the strip out for tabs that say `labels` on a screen `width` wide, keeping how far it's scrolled.
    /// The filter text keeps its room at the right, and the tabs scroll in the rest.
    pub fn lay_out(&mut self, labels: &[(String, usize)], width: f64, measure: Measure) {
        let labels: Vec<String> = labels.iter().map(|(title, count)| tab_label(title, *count)).collect();
        (self.widths, self.width, self.filter) = (tab_widths(&labels, measure), width, filter_room(width));
        self.scroll_to(self.bar.scroll);
    }

    /// Scrolls the tabs to `scroll`, or as near as can be.
    pub fn scroll_to(&mut self, scroll: f64) {
        self.bar = TabBar::new(&self.widths, self.width, self.filter, scroll);
    }

    /// Scrolls the tabs so tab `k` is all in view.
    pub fn reveal(&mut self, k: usize) {
        self.scroll_to(self.bar.showing(k));
    }

    /// The mouse went down at a place on the screen: says what it's on, if it's on the strip. A tab is
    /// picked up, to move it, and an arrow scrolls the tabs most of the way across what shows.
    pub fn press(&mut self, x: f64, y: f64) -> Option<Strip> {
        let on = self.bar.at(x, y)?;
        match on {
            Strip::Tab(tab) => self.drag = Some(Drag { tab, down: x, now: x, grab: x - self.bar.x(tab), moved: false }),
            Strip::Back => self.scroll_to(self.bar.scroll - self.bar.room * 0.7),
            Strip::Forward => self.scroll_to(self.bar.scroll + self.bar.room * 0.7),
            Strip::Plus | Strip::Filter | Strip::Gap => {}
        }
        Some(on)
    }

    /// The mouse moved to `x` with its button down. Says whether it's moving a tab.
    pub fn drag_to(&mut self, x: f64) -> bool {
        let Some(drag) = &mut self.drag else { return false };
        drag.now = x;
        drag.moved |= (x - drag.down).abs() > 4.0;
        drag.moved
    }

    /// The button's up: the tab that was moved, and the place among the tabs it lands in, if one was.
    pub fn release(&mut self) -> Option<(usize, usize)> {
        let drag = self.drag.take().filter(|drag| drag.moved)?;
        Some((drag.tab, self.bar.slot(drag.tab, drag.now)))
    }

    /// A frame has passed: a tab held near an end of the tabs scrolls them that way, for as long as there's
    /// more. Says whether it did.
    pub fn pull(&mut self) -> bool {
        let bar = &self.bar;
        let pull = self.drag.as_ref().filter(|drag| drag.moved && bar.scrolls).map_or(0.0, |drag| match drag.now {
            x if x < bar.left + DRAG_EDGE && bar.more().0 => -DRAG_SCROLL,
            x if x > bar.left + bar.room - DRAG_EDGE && bar.more().1 => DRAG_SCROLL,
            _ => 0.0,
        });
        if pull != 0.0 {
            self.scroll_to(self.bar.scroll + pull);
        }
        pull != 0.0
    }

    /// The mouse is at a place on the screen, or off the strip with `None`: says what it's over, and
    /// whether what a single click acts on there has changed, to draw again. Tabs, the button and the
    /// arrows act on one click; the filter text and gaps don't.
    pub fn point(&mut self, at: Option<(f64, f64)>) -> (Option<Strip>, bool) {
        let on = at.and_then(|(x, y)| self.bar.at(x, y));
        let acts = on.filter(|on| !matches!(on, Strip::Filter | Strip::Gap));
        let on_filter = (on == Some(Strip::Filter)).then(|| self.on_filter.unwrap_or_else(js_sys::Date::now));
        let came = std::mem::replace(&mut self.on_filter, on_filter).is_some() != on_filter.is_some();
        (on, std::mem::replace(&mut self.hover, acts) != acts || came)
    }

    /// A tab being moved: which, where on screen it is now, and where the mark goes for the place it would
    /// land, if that's another place.
    pub fn ghost(&self) -> Option<(usize, f64, Option<f64>)> {
        let drag = self.drag.as_ref().filter(|drag| drag.moved)?;
        let slot = self.bar.slot(drag.tab, drag.now);
        Some((drag.tab, drag.now - drag.grab, (slot != drag.tab).then(|| self.bar.slot_x(drag.tab, slot))))
    }
}

/// The strip, to draw.
pub struct Scene<'a> {
    /// Each tab's title and count.
    pub labels: &'a [(String, usize)],
    pub tabs: &'a Tabs,
    pub current: usize,
    /// Whether the cursor is on the strip, on the current tab.
    pub cursor: bool,
    /// The current tab's filter text, and how it splits into pieces that are dark or, if not, grey.
    pub filter: &'a str,
    pub pieces: fn(&str) -> Vec<(&str, bool)>,
    /// A tab lit up as the place something dragged from under the strip would go.
    pub drop: Option<usize>,
    /// The tabs that are live, the one under the mouse and the cursor's, each with for how long: a title
    /// too long for its tab goes round, and so does the showing tab's filter text.
    pub live: &'a [(usize, f64)],
}

/// A filter text all in grey.
pub fn plain(text: &str) -> Vec<(&str, bool)> {
    vec![(text, false)]
}

/// What a tab says: its title and count. Tabs are sized to fit it.
pub fn tab_label(title: &str, count: usize) -> String {
    format!("{title}  {count}")
}

/// Draws the tabs over whatever scrolled under them: the current one dark and underlined, then the button
/// that adds a tab, and the current tab's filter text at the right. Tabs that don't fit are cut off at arrows.
pub fn draw_tabs(ctx: &Ctx, f: &Frame, s: &Scene) {
    let t = f.theme;
    // Whatever was drawn before may have been scrolled: the strip stays put.
    let _ = ctx.set_transform(f.dpr, 0.0, 0.0, f.dpr, 0.0, 0.0);
    let (bar, mid) = (&s.tabs.bar, TABS_H / 2.0);
    let ghost = s.tabs.ghost();
    fill(ctx, 0.0, 0.0, f.size.0, TABS_H, t.bg);
    fill(ctx, 0.0, TABS_H - 1.0, f.size.0, 1.0, t.border);
    let dragged = ghost.map(|(k, ..)| k);
    let tab = |k: usize, x: f64, lifted: bool| {
        let ((title, count), w) = (&s.labels[k], bar.spans[k].1);
        let around = (x, mid - 14.0, w, 28.0);
        if lifted {
            set_shadow(ctx, true);
            rounded(ctx, around, 6.0, Some(t.surface), Some(t.border));
            set_shadow(ctx, false);
        } else if k == s.current && s.cursor {
            rounded(ctx, around, 6.0, Some(t.cursor), None);
        } else if s.tabs.hover == Some(Strip::Tab(k)) && k != s.current {
            rounded(ctx, around, 6.0, Some(HOVER), None);
        }
        if s.drop == Some(k) {
            ctx.set_global_alpha(0.12);
            rounded(ctx, around, 6.0, Some(t.accent), None);
            ctx.set_global_alpha(1.0);
            rounded(ctx, around, 6.0, None, Some(t.accent));
        }
        if k == s.current && !lifted {
            fill(ctx, x + 4.0, TABS_H - 2.0, w - 8.0, 2.0, t.accent);
        }
        set_font(ctx, UI_BOLD);
        let count = count.to_string();
        let room = w - 2.0 * TAB_PAD - width(ctx, &count) - 8.0;
        ctx.set_fill_style_str(if k == s.current { t.text } else { t.muted });
        set_live(live_of(s.live, &k));
        text_in(ctx, f, title, x + TAB_PAD, mid, room);
        set_live(None);
        ctx.set_fill_style_str(t.muted);
        right_text(ctx, &count, x + w - TAB_PAD, mid);
    };
    // Only the tabs in their room show: the rest are scrolled out of it.
    ctx.save();
    ctx.begin_path();
    ctx.rect(bar.left, 0.0, bar.room, TABS_H);
    ctx.clip();
    for k in 0..s.labels.len().min(bar.spans.len()) {
        // A tab being dragged stays in its place, faded.
        ctx.set_global_alpha(if Some(k) == dragged { 0.35 } else { 1.0 });
        tab(k, bar.x(k), false);
    }
    ctx.set_global_alpha(1.0);
    ctx.restore();
    // A button: a mark in a square that's washed over under the mouse.
    let button = |on: Strip, x: f64, w: f64, mark: &str| {
        let hover = s.tabs.hover == Some(on);
        if hover {
            rounded(ctx, (x, mid - 14.0, w, 28.0), 6.0, Some(HOVER), None);
        }
        set_font(ctx, HEADING);
        ctx.set_fill_style_str(if hover { t.text } else { t.muted });
        text(ctx, mark, x + (w - width(ctx, mark)) / 2.0, mid);
    };
    let (back, forward) = bar.more();
    if back {
        button(Strip::Back, bar.left - SCROLL_W, SCROLL_W, "‹");
    }
    if forward {
        button(Strip::Forward, bar.left + bar.room, SCROLL_W, "›");
    }
    let plus = bar.plus_x();
    button(Strip::Plus, plus, PLUS_W, "+");
    set_font(ctx, UI);
    ctx.set_fill_style_str(t.muted);
    // The filter text ends at the page's right edge, in pieces that are grey or dark.
    // It goes round while the mouse is on it, or while the cursor is on the strip.
    let pointed = s.tabs.on_filter.map(|since| js_sys::Date::now() - since);
    set_live(pointed.or(live_of(s.live, &s.current).filter(|_| s.cursor)));
    draw_in(ctx, f, s.filter, f.size.0 - PAD, mid, filter_room(f.size.0), true, &|filter, x| {
        let mut x = x;
        for (piece, dark) in (s.pieces)(filter) {
            ctx.set_fill_style_str(if dark { t.text } else { t.muted });
            text(ctx, piece, x, mid);
            x += width(ctx, piece);
        }
    });
    set_live(None);
    // A dragged tab lifts off the strip and follows the mouse. The mark for where it would land is drawn
    // over it, and taller, so the tab in hand never hides it.
    if let Some((k, x, mark)) = ghost.filter(|(k, ..)| *k < bar.spans.len()) {
        tab(k, x, true);
        if let Some(x) = mark.filter(|x| bar.left - 2.0 <= *x && *x <= bar.left + bar.room + 2.0) {
            fill(ctx, x - 1.5, 2.0, 3.0, TABS_H - 4.0, t.accent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_are_as_wide_as_their_labels_up_to_a_cap() {
        let labels = ["Mine".to_string(), "x".repeat(60)];
        assert_eq!(tab_widths(&labels, &|_, _, _| 10.0), [MIN_TAB_W, MAX_TAB_W]);
    }

    #[test]
    fn tabs_that_fit_sit_before_the_plus_and_the_filter() {
        let bar = TabBar::new(&[100.0, 100.0], 1000.0, 300.0, 50.0);
        assert_eq!((bar.scrolls, bar.scroll, bar.left, bar.room), (false, 0.0, PAD, 204.0));
        assert_eq!((bar.x(1), bar.plus_x(), bar.more()), (PAD + 104.0, PAD + 208.0, (false, false)));
        use Strip::*;
        let at = |x: f64| bar.at(x, 10.0);
        assert_eq!([at(50.0), at(150.0), at(bar.plus_x() + 5.0), at(bar.plus_x() + PLUS_W + 5.0), at(900.0)], [Some(Tab(0)), Some(Tab(1)), Some(Plus), Some(Filter), Some(Filter)]);
        assert_eq!(bar.at(50.0, TABS_H + 1.0), None);
    }

    #[test]
    fn tabs_that_dont_fit_scroll_between_arrows() {
        // Six tabs of 100 need 620; the screen leaves them 400 - 16 - 4 - 28 - 32 - 100 = 220, less the arrows.
        let widths = [100.0; 6];
        let bar = TabBar::new(&widths, 400.0, 100.0, 0.0);
        assert_eq!((bar.scrolls, bar.left, bar.room, bar.more()), (true, PAD + SCROLL_W, 172.0, (false, true)));
        use Strip::*;
        assert_eq!(bar.at(bar.left - 5.0, 10.0), Some(Gap), "no arrow when there's nothing that way");
        assert_eq!((bar.at(bar.left + bar.room + 5.0, 10.0), bar.at(bar.plus_x() + 5.0, 10.0)), (Some(Forward), Some(Plus)));
        assert_eq!(bar.at(bar.left + 110.0, 10.0), Some(Tab(1)));
        // Showing the last tab scrolls just far enough, and no further than there is.
        let end = TabBar::new(&widths, 400.0, 100.0, bar.showing(5));
        assert_eq!((end.scroll, end.more(), end.showing(5), end.showing(0)), (620.0 - 172.0, (true, false), 620.0 - 172.0, 0.0));
        assert_eq!(end.at(end.left + end.room - 5.0, 10.0), Some(Tab(5)));
        assert_eq!(TabBar::new(&widths, 400.0, 100.0, 9999.0).scroll, 620.0 - 172.0);
        assert_eq!(end.at(end.left - 5.0, 10.0), Some(Back));
    }

    #[test]
    fn a_dragged_tab_lands_among_the_others() {
        let bar = TabBar { spans: vec![(0.0, 100.0), (100.0, 100.0), (200.0, 100.0)], left: 0.0, room: 300.0, scrolls: false, scroll: 0.0 };
        assert_eq!([bar.slot(0, 20.0), bar.slot(0, 160.0), bar.slot(0, 260.0)], [0, 1, 2]);
        assert_eq!([bar.slot(2, 20.0), bar.slot(2, 120.0), bar.slot(2, 290.0)], [0, 1, 2]);
        assert_eq!([bar.slot_x(0, 1), bar.slot_x(0, 2), bar.slot_x(2, 0)], [198.0, 302.0, -2.0]);
    }

    #[test]
    fn a_tab_is_picked_up_moved_and_let_go() {
        let mut tabs = Tabs::default();
        tabs.lay_out(&[("One".into(), 1), ("Two".into(), 2), ("Three".into(), 3)], 1000.0, &|_, _, _| 10.0);
        assert_eq!(tabs.bar.spans.len(), 3);
        assert_eq!((tabs.press(PAD + 20.0, 10.0), tabs.ghost()), (Some(Strip::Tab(0)), None), "a press alone moves nothing");
        assert!(!tabs.drag_to(PAD + 22.0) && tabs.drag_to(PAD + 2.0 * MIN_TAB_W + 120.0));
        assert_eq!(tabs.ghost().map(|(tab, x, mark)| (tab, x, mark.is_some())), Some((0, PAD + 2.0 * MIN_TAB_W + 100.0, true)));
        assert_eq!((tabs.release(), tabs.release()), (Some((0, 2)), None));
        assert_eq!((tabs.press(PAD + 20.0, 10.0), tabs.release()), (Some(Strip::Tab(0)), None), "a click is no move");
        assert_eq!((tabs.point(Some((PAD + 20.0, 10.0))), tabs.point(Some((PAD + 30.0, 10.0))), tabs.point(None)), ((Some(Strip::Tab(0)), true), (Some(Strip::Tab(0)), false), (None, true)));
    }
}
