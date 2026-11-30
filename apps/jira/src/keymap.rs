//! The Jira app's default keymaps. Parsing and key handling live in the vimkeys crate.

pub use vimkeys::{event_key, spelled, Mode};

use crate::commands::{Action, Scope, COMMANDS};

/// The bindings vim keys come with. Your config's `map` lines go on top of them.
pub const DEFAULT: &str = r#"map j down
map k up
map h left
map l right
map <Down> down
map <Up> up
map <Left> left
map <Right> right
map <S-Down> select-down
map <S-Up> select-up
map gg top
map G bottom
map <C-d> half-down
map <C-u> half-up
map <C-f> page-down
map <C-b> page-up
map } next
map { prev
map ]v next-view
map [v prev-view
map gt next-view
map gT prev-view
map v visual
map V visual
map <Esc> deselect
map : command
map / search
map n search-next
map N search-prev
map ? help
map zz center
map > status-next
map <lt> status-prev
map s status
map ga assign
nmap c insert
vmap c comment
map o comment
nmap o new

nmap <CR> open
nmap - back
nmap <BS> back
nmap yy copy
vmap y copy
nmap <C-s> write
nmap <C-l> refresh
nmap <C-o> jump-back
nmap <C-i> jump-forward
nmap dd done
nmap x done
nmap za fold
nmap zo fold-open
nmap zc fold-close
nmap zM fold-all
nmap zR fold-none
nmap gx browse
nmap gb layout
nmap gp priority
nmap gl labels
nmap gs sprint
nmap i insert
nmap I insert
nmap a insert
nmap A insert
nmap g<lt> tab-left
nmap g> tab-right
nmap g/ filter
nmap u undo
nmap <C-r> redo
"#;

/// The bindings standard keys come with, for people who don't use vim: arrows, Ctrl+Z, Ctrl+C and the like.
pub const STANDARD: &str = r#"map <Down> down
map <Up> up
map <Left> left
map <Right> right
map <S-Down> select-down
map <S-Up> select-up
map <C-Up> top
map <C-Down> bottom
map <Tab> next
map <S-Tab> prev
map <A-Right> next-view
map <A-Left> prev-view
map <CR> open
map <Esc> deselect
map <BS> back
map <Space> fold
map <Del> done
map <C-c> copy
map <C-z> undo
map <C-y> redo
map <C-s> write
map <C-r> refresh
map <C-f> search
map <C-g> search-next
map : command
map ? help
map <C-k> command
map > status-next
map <lt> status-prev
map s status
map a assign
map c comment
map n new
map b layout
map e edit
map <S-Left> tab-left
map <S-Right> tab-right
map f filter
map g browse
"#;

pub type Keymap = vimkeys::Keymap<Action>;

/// What's wrong with one `map` or `unmap` line, if anything.
pub fn check(line: &str) -> Result<(), String> {
    vimui::commands::check_map(COMMANDS, line)
}

/// Parses a keymap into one for the main screen and one for an open issue. A binding to a command only the
/// other screen has is left out, so a key can do one thing in each.
pub fn parse(text: &str) -> Result<(Keymap, Keymap), String> {
    vimui::commands::keymaps(COMMANDS, text, [Scope::Main, Scope::Issue], Action::Command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_keymaps_parse() {
        let (main, issue) = parse(DEFAULT).unwrap();
        assert_eq!(main.keys(Mode::Normal, Action::Left), ["h", "<Left>"]);
        assert!(issue.keys(Mode::Normal, Action::Left).is_empty(), "an issue has no columns");
        assert_eq!(main.keys(Mode::Normal, Action::StatusPrev), ["<"]);
        assert_eq!(issue.keys(Mode::Normal, Action::Back), ["-", "<BS>"]);
        let (map, _) = parse(STANDARD).unwrap();
        assert_eq!(map.keys(Mode::Normal, Action::Undo), ["<C-z>"]);
    }
}
