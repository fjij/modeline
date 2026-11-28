//! The review app's default keymaps. Parsing and key handling live in the vimkeys crate.

pub use vimkeys::{event_key, spelled, Mode};

use crate::commands::{Action, Scope, COMMANDS};

/// The bindings vim keys come with. Your config's `map` lines go on top of them.
pub const DEFAULT: &str = r#"map j down
map k up
map <Down> down
map <Up> up
map <S-Down> select-down
map <S-Up> select-up
map gg top
map G bottom
map <C-d> half-down
map <C-u> half-up
map <C-f> page-down
map <C-b> page-up
map ]f next-file
map [f prev-file
map ]c next-hunk
map [c prev-hunk
map ]o next-owned
map [o prev-owned
map ]t next-thread
map [t prev-thread
map ]n next-new
map [n prev-new
map } next-object
map { prev-object
map <Tab> next-todo
map <S-Tab> prev-todo
map v visual
map V visual
map <Esc> deselect
map : command
map / search
map n search-next
map N search-prev
map ? help

nmap <CR> open
nmap - back
nmap gO owned-only
nmap O folder-above
nmap yy copy
nmap e edit
nmap <C-s> write
nmap <C-l> refresh
vmap y copy
nmap p paste
nmap P paste-above
nmap o comment
nmap o folder
nmap <C-o> jump-back
nmap <C-i> jump-forward
nmap <BS> back
nmap dd done
nmap x done
nmap i insert
nmap a insert
nmap A insert
nmap I insert-start
nmap c change
nmap S change
nmap r reply
nmap gr resolve
nmap za fold
nmap zo fold-open
nmap zc fold-close
nmap zM fold-all
nmap zR unfold-all
map zz center
map <Space>h panel-left
map <Space>l panel-right
map <Left> panel-left
map <Right> panel-right
map <Left> prev-tab
map <Right> next-tab
nmap h prev-tab
nmap l next-tab
nmap gT prev-tab
nmap gt next-tab
nmap H tab-left
nmap L tab-right
nmap gx browse
nmap u undo
nmap <C-r> redo

vmap d done
vmap x done
vmap c comment
vmap o comment
vmap r reply
"#;

/// The bindings standard keys come with, for people who don't use vim: arrows, Ctrl+Z, Ctrl+C and the like.
pub const STANDARD: &str = r#"map <Down> down
map <Up> up
map <S-Down> select-down
map <S-Up> select-up
map <C-Up> top
map <C-Down> bottom
map <Left> panel-left
map <Right> panel-right
map <Left> prev-tab
map <Right> next-tab
map <S-Left> tab-left
map <S-Right> tab-right
map <Tab> next-object
map <S-Tab> prev-object
map <A-Down> next-todo
map <A-Up> prev-todo
map <CR> open
map <Esc> deselect
map <BS> back
map <Space> fold
map <Del> done
map <C-x> done
map <C-c> copy
map <C-v> paste
map <C-z> undo
map <C-y> redo
map <C-s> write
map <C-r> refresh
map <C-f> search
map <C-g> search-next
map : command
map ? help
map <C-k> command
nmap c comment
nmap e edit
nmap r reply
nmap t resolve
nmap n comment
nmap n folder
nmap g browse
nmap o owned-only
"#;

pub type Keymap = vimkeys::Keymap<Action>;

/// What's wrong with one `map` or `unmap` line, if anything.
pub fn check(line: &str) -> Result<(), String> {
    vimui::commands::check_map(COMMANDS, line)
}

/// Parses a keymap into one for the inbox and one for PRs. A binding to a command only the other screen has is
/// left out, so a key can do one thing in the inbox and another in a PR.
pub fn parse(text: &str) -> Result<(Keymap, Keymap), String> {
    vimui::commands::keymaps(COMMANDS, text, [Scope::Inbox, Scope::Pr], Action::Command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_keymaps_parse() {
        let (inbox, pr) = parse(DEFAULT).unwrap();
        assert_eq!((inbox.keys(Mode::Normal, Action::Folder), inbox.keys(Mode::Normal, Action::Comment)), (vec!["o".to_string()], vec![]), "o makes a folder in the inbox");
        assert_eq!((pr.keys(Mode::Normal, Action::Folder), pr.keys(Mode::Normal, Action::Comment)), (vec![], vec!["o".to_string()]), "and comments in a PR");
        let (map, _) = parse(STANDARD).unwrap();
        assert_eq!(map.keys(Mode::Normal, Action::Undo), ["<C-z>"]);
        assert!(map.binds(Mode::Visual, Action::SelectDown));
    }
}
