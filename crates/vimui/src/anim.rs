//! Eases what's drawn toward the layout, like the kanban board: rows slide to their new tops, new rows fade in,
//! and the scroll glides. Rows are matched across layouts by identity, so it doesn't matter
//! what changed.

use std::collections::HashMap;
use std::hash::Hash;

use crate::rows::Rows;

/// Time constant of a slide in ms. Things cover 95% of the way in three times this.
const SLIDE_MS: f64 = 40.0;
const FADE_MS: f64 = 120.0;

/// What was drawn last frame.
pub struct Anim<R> {
    pub rows: Rows<R>,
    /// Each row's opacity, rising as it fades in.
    pub fade: Vec<f64>,
    pub scroll: f64,
}

impl<R> Default for Anim<R> {
    fn default() -> Self {
        Anim { rows: Rows::default(), fade: Vec::new(), scroll: 0.0 }
    }
}

impl<R: Copy + Eq + Hash> Anim<R> {
    /// Advances `dt` ms toward `target`. Returns whether anything is still moving. An infinite `dt` jumps there.
    pub fn step(&mut self, target: &Rows<R>, scroll: f64, dt: f64) -> bool {
        let slide = 1.0 - (-dt / SLIDE_MS).exp();
        let fade = dt / FADE_MS;
        let last: HashMap<R, (f64, f64)> =
            self.rows.rows.iter().zip(self.rows.tops.iter().zip(&self.fade)).map(|(&r, (&top, &alpha))| (r, (top, alpha))).collect();
        let (mut tops, mut alphas) = (Vec::new(), Vec::new());
        for (i, (row, &to)) in target.rows.iter().zip(&target.tops).enumerate() {
            // A new row appears just below the one above it and fades in. Rows keep their heights as they move,
            // so a file's header stays put while what's under it opens or closes.
            let below = tops.last().map_or(to, |&top: &f64| top + target.heights[i - 1]);
            let (from, alpha) = last.get(row).copied().unwrap_or((below, 0.0));
            tops.push(ease(from, to, slide));
            alphas.push((alpha + fade).min(1.0));
        }
        let moving = tops.iter().zip(&target.tops).any(|(a, b)| a != b) || alphas.iter().any(|&a| a < 1.0);
        self.rows = Rows { rows: target.rows.clone(), tops, heights: target.heights.clone(), height: target.height, units: target.units.clone() };
        self.fade = alphas;
        self.scroll = ease(self.scroll, scroll, slide);
        moving || self.scroll != scroll
    }
}

/// How long an image takes to zoom in or out, in ms.
pub const ZOOM_MS: f64 = 220.0;
/// Space around a zoomed-in image.
const ZOOM_MARGIN: f64 = 32.0;

/// A box on screen: x, y, width and height.
pub type Rect = (f64, f64, f64, f64);

/// Where an image is `t` (0 to 1) of the way from `from` to as big as fits on a `screen`, centred. It grows no
/// bigger than its `natural` size, unless it's already shown bigger.
pub fn zoom(from: Rect, natural: (f64, f64), screen: (f64, f64), t: f64) -> Rect {
    let fit = ((screen.0 - 2.0 * ZOOM_MARGIN) / natural.0).min((screen.1 - 2.0 * ZOOM_MARGIN) / natural.1).min(1.0).max(from.2 / natural.0);
    let (w, h) = (natural.0 * fit, natural.1 * fit);
    let to = ((screen.0 - w) / 2.0, (screen.1 - h) / 2.0, w, h);
    // Starts and ends gently.
    let k = t * t * (3.0 - 2.0 * t);
    let mix = |a: f64, b: f64| a + (b - a) * k;
    (mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2), mix(from.3, to.3))
}

/// Moves `from` a fraction `k` of the way to `to`, snapping when it lands within half a pixel.
fn ease(from: f64, to: f64, k: f64) -> f64 {
    let v = from + (to - from) * k;
    if (to - v).abs() < 0.5 { to } else { v }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zooms_from_its_place_to_the_screen() {
        let from = (100.0, 500.0, 200.0, 100.0);
        assert_eq!(zoom(from, (2000.0, 1000.0), (1064.0, 800.0), 0.0), from);
        assert_eq!(zoom(from, (2000.0, 1000.0), (1064.0, 800.0), 1.0), (32.0, 150.0, 1000.0, 500.0), "fits the width");
        assert_eq!(zoom(from, (400.0, 200.0), (1064.0, 800.0), 1.0), (332.0, 300.0, 400.0, 200.0), "no bigger than it is");
    }

    fn rows(list: &[(char, f64)]) -> Rows<char> {
        let tops: Vec<f64> = list.iter().map(|r| r.1).collect();
        let heights = (0..tops.len()).map(|i| tops.get(i + 1).unwrap_or(&100.0) - tops[i]).collect();
        let units = (0..list.len()).map(Some).collect();
        Rows { rows: list.iter().map(|r| r.0).collect(), tops, heights, height: 100.0, units }
    }

    #[test]
    fn rows_slide_and_new_ones_fade_in_from_the_row_above() {
        let mut anim = Anim::default();
        anim.step(&rows(&[('a', 0.0), ('b', 10.0)]), 0.0, f64::INFINITY);
        // Unfolding 'a' puts 'x' under it and pushes 'b' down.
        let target = rows(&[('a', 0.0), ('x', 10.0), ('b', 50.0)]);
        assert!(anim.step(&target, 0.0, 16.0));
        let (x, b) = (anim.rows.tops[1], anim.rows.tops[2]);
        assert_eq!(x, 10.0, "x appears just below a");
        assert_eq!(anim.rows.h(0), 10.0, "a keeps its height");
        assert!(10.0 < b && b < 50.0, "b slides: {b}");
        assert!(anim.fade[1] < 1.0 && anim.fade[2] == 1.0);
        assert!(!anim.step(&target, 0.0, 1000.0));
        assert_eq!(anim.rows.tops, target.tops);
    }

    #[test]
    fn scroll_glides() {
        let mut anim = Anim::default();
        let target = rows(&[('a', 0.0)]);
        anim.step(&target, 0.0, f64::INFINITY);
        assert!(anim.step(&target, 200.0, 16.0));
        assert!(0.0 < anim.scroll && anim.scroll < 200.0);
    }
}
