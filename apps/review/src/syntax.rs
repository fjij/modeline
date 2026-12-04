//! Colours a diff's lines, with the shared highlighter.

pub use modeline::syntax::*;

use crate::diff::{Hunk, Kind};

/// Highlights each line of a file's hunks. A hunk starts fresh, and its old and new sides each carry their own
/// state, since a change can open or close a comment on one side only.
pub fn hunks(path: &str, hunks: &mut [Hunk]) {
    let Some(lang) = for_path(path) else { return };
    for hunk in hunks {
        let (mut old, mut new) = (State::Code, State::Code);
        for l in &mut hunk.lines {
            let text = crate::view::expand(&l.text);
            l.tokens = match l.kind {
                Kind::Remove => line(lang, &text, &mut old),
                Kind::Add => line(lang, &text, &mut new),
                Kind::Context => {
                    line(lang, &text, &mut old);
                    line(lang, &text, &mut new)
                }
            };
        }
    }
}
