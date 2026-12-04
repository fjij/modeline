//! The board's default keymaps. Parsing and key handling live in the vimkeys crate.

pub use vimkeys::{event_key, spelled, Mode};

use crate::commands::{named, Action, COMMANDS};

/// The bindings vim keys come with. Your config's `map` lines go on top of them.
pub const DEFAULT: &str = r#"map h left
map j down
map k up
map l right
map <Left> left
map <Down> down
map <Up> up
map <Right> right
map gg top
map G bottom
map 0 first-column
map ^ first-column
map $ last-column
map v visual
map V visual
map <Esc> deselect
map / search
map n search-next
map N search-prev
map : command

nmap o new
nmap O new-above
nmap go column
nmap gO column-before
nmap i rename
nmap a rename
nmap A rename
nmap <CR> rename
nmap I rename-start
nmap r change
nmap c change
nmap S change
nmap dd delete
nmap x delete
nmap yy yank
nmap Y yank
nmap p paste
nmap P paste-before
nmap u undo
nmap <C-r> redo
nmap . repeat

vmap d delete
vmap x delete
vmap y yank
"#;

/// The bindings standard keys come with, for people who don't use vim: arrows, Ctrl+Z, Ctrl+C and the like.
pub const STANDARD: &str = r#"map <Left> left
map <Down> down
map <Up> up
map <Right> right
map <C-Up> top
map <C-Down> bottom
map <A-Left> move-left
map <A-Down> move-down
map <A-Up> move-up
map <A-Right> move-right
map <Esc> deselect
map : command
map <C-k> command
map <C-f> search
map <C-g> search-next
map <CR> rename
map n new
map c column
map <Del> delete
map <C-x> delete
map <C-c> yank
map <C-v> paste
map <C-z> undo
map <C-y> redo
"#;

pub type Keymap = vimkeys::Keymap<Action>;

/// What's wrong with one `map` or `unmap` line, if anything.
pub fn check(line: &str) -> Result<(), String> {
    modeline::commands::check_map(COMMANDS, line)
}

/// Parses a keymap. It must bind the command line, since that's where the config is edited from.
pub fn parse(text: &str) -> Result<Keymap, String> {
    let map = vimkeys::parse(text, |name| named(name).map(|c| c.action))?;
    if !map.binds(Mode::Normal, Action::Command) {
        return Err("bind command in normal mode, or you can't get back here".into());
    }
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vimkeys::parse_keys as keys;

    #[test]
    fn both_keymaps_parse() {
        let map = parse(DEFAULT).unwrap();
        assert_eq!(map.keys(Mode::Normal, Action::SelectLeft), ["h", "<Left>"]);
        assert!(map.keys(Mode::Normal, Action::Help).is_empty(), "help is a command, not a key");
        let standard = parse(STANDARD).unwrap();
        assert_eq!(standard.keys(Mode::Normal, Action::Undo), ["<C-z>"]);
    }

    #[test]
    fn modes_are_separate() {
        let map = parse(DEFAULT).unwrap();
        assert_eq!(map.exact(Mode::Visual, &keys("d")), Some(Action::Delete));
        assert!(!map.is_prefix(Mode::Visual, &keys("d")), "visual d runs at once");
        assert_eq!(map.exact(Mode::Normal, &keys("d")), None);
        assert_eq!(map.exact(Mode::Normal, &keys("dd")), Some(Action::Delete));
    }

    #[test]
    fn requires_a_way_back_to_the_command_line() {
        assert!(parse("map x undo").is_err());
        assert!(parse("map x undo\nmap : command").is_ok());
    }
}
