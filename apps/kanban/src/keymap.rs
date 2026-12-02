//! The board's actions and default keymap. Parsing and key handling live in the vimkeys crate.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    SelectLeft,
    SelectDown,
    SelectUp,
    SelectRight,
    FirstTask,
    LastTask,
    FirstColumn,
    LastColumn,
    MoveLeft,
    MoveDown,
    MoveUp,
    MoveRight,
    InsertBelow,
    InsertAbove,
    NewColumnAfter,
    NewColumnBefore,
    Rename,
    RenameStart,
    Change,
    Delete,
    Yank,
    PasteAfter,
    PasteBefore,
    Visual,
    Search,
    SearchNext,
    SearchPrev,
    Deselect,
    Undo,
    Redo,
    Repeat,
    Help,
    EditKeymap,
    Install,
    Export,
    Import,
}

/// Every action with its config name and help text, in help-panel order.
pub const ACTIONS: &[vimkeys::ActionInfo<Action>] = &[
    (Action::SelectLeft, "select_left", "select left"),
    (Action::SelectDown, "select_down", "select down"),
    (Action::SelectUp, "select_up", "select up"),
    (Action::SelectRight, "select_right", "select right"),
    (Action::FirstTask, "first_task", "first task (or nth)"),
    (Action::LastTask, "last_task", "last task (or nth)"),
    (Action::FirstColumn, "first_column", "first column"),
    (Action::LastColumn, "last_column", "last column"),
    (Action::MoveLeft, "move_left", "move left"),
    (Action::MoveDown, "move_down", "move down"),
    (Action::MoveUp, "move_up", "move up"),
    (Action::MoveRight, "move_right", "move right"),
    (Action::InsertBelow, "insert_below", "new task below"),
    (Action::InsertAbove, "insert_above", "new task above"),
    (Action::NewColumnAfter, "new_column_after", "new column after"),
    (Action::NewColumnBefore, "new_column_before", "new column before"),
    (Action::Rename, "rename", "rename"),
    (Action::RenameStart, "rename_start", "rename from start"),
    (Action::Change, "change", "edit title, all selected"),
    (Action::Delete, "delete", "delete"),
    (Action::Yank, "yank", "yank"),
    (Action::PasteAfter, "paste_after", "paste after"),
    (Action::PasteBefore, "paste_before", "paste before"),
    (Action::Visual, "visual", "visual mode"),
    (Action::Search, "search", "search"),
    (Action::SearchNext, "search_next", "next match"),
    (Action::SearchPrev, "search_prev", "previous match"),
    (Action::Deselect, "deselect", "deselect / leave visual"),
    (Action::Undo, "undo", "undo"),
    (Action::Redo, "redo", "redo"),
    (Action::Repeat, "repeat", "repeat last change"),
    (Action::Help, "help", "toggle help"),
    (Action::EditKeymap, "edit_keymap", "edit keymap"),
    (Action::Install, "install", "install as an app"),
    (Action::Export, "export", "save your board to a file"),
    (Action::Import, "import", "load your board from a file"),
];

pub const DEFAULT: &str = r#"" Keymap in vim notation, one binding per line:
"   map <keys> <action>     normal and visual mode
"   nmap <keys> <action>    normal mode only
"   vmap <keys> <action>    visual mode only (xmap works too)
" Keys can be sequences (gg, dd, ,x) and special keys: <CR> <Esc> <Space>
" <Tab> <BS> <Del> <Up> <Down> <Left> <Right> <lt>, with modifiers
" <C-x> (Ctrl), <A-x> (Alt), <D-x> (Cmd), <S-Tab> (Shift, special keys only).
" Typing a number first gives a count: 3j, 5dd, 2p, 4G.
" Later lines override earlier ones. Save an empty keymap to reset.
"
" Actions: select_left select_down select_up select_right first_task
" last_task first_column last_column move_left move_down move_up move_right
" insert_below insert_above new_column_after new_column_before rename
" rename_start change delete yank paste_after paste_before visual search
" search_next search_prev deselect undo redo repeat help edit_keymap install
" export import

map h select_left
map j select_down
map k select_up
map l select_right
map <Left> select_left
map <Down> select_down
map <Up> select_up
map <Right> select_right
map gg first_task
map G last_task
map 0 first_column
map ^ first_column
map $ last_column
map v visual
map V visual
map <Esc> deselect
map / search
map n search_next
map N search_prev
map ? help
map : edit_keymap
map gA install
map gS export
map gL import

nmap o insert_below
nmap O insert_above
nmap go new_column_after
nmap gO new_column_before
nmap i rename
nmap a rename
nmap A rename
nmap <CR> rename
nmap I rename_start
nmap r change
nmap c change
nmap S change
nmap dd delete
nmap x delete
nmap yy yank
nmap Y yank
nmap p paste_after
nmap P paste_before
nmap u undo
nmap <C-r> redo
nmap . repeat

vmap d delete
vmap x delete
vmap y yank
"#;

pub use vimkeys::{event_key, Mode};

pub type Keymap = vimkeys::Keymap<Action>;

/// Parses a keymap. It must bind edit_keymap, or you couldn't get back to fix it.
pub fn parse(text: &str) -> Result<Keymap, String> {
    let map = vimkeys::parse(text, |name| vimkeys::named(ACTIONS, name))?;
    if !map.binds(Mode::Normal, Action::EditKeymap) {
        return Err("bind edit_keymap in normal mode, or you can't get back here".into());
    }
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vimkeys::parse_keys as keys;

    #[test]
    fn default_keymap_binds_every_action_but_moves() {
        let map = parse(DEFAULT).unwrap();
        for (action, name, _) in ACTIONS.iter().filter(|(a, _, _)| !crate::nav::is_move(*a)) {
            assert!(map.binds(Mode::Normal, *action) || map.binds(Mode::Visual, *action), "{name} is unbound");
        }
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
    fn requires_a_way_back_to_the_keymap() {
        assert!(parse("map x undo").is_err());
        assert!(parse("map x undo\nmap : edit_keymap").is_ok());
    }
}
