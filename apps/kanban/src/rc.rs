//! Your config: a file of commands, each of which can also be typed on the command line. Pure.

pub use modeline::rc::Paint;
use modeline::rc::commands;

/// The config's command that starts with a colour's name.
const KEYED: &[&str] = &["color"];

/// What the config comes to.
#[derive(Clone, Debug, PartialEq)]
pub struct Rc {
    /// Whether keys are the standard ones, not vim's.
    pub standard: bool,
    /// The `map` and `unmap` lines, in order: bindings on top of the ones the keys come with.
    pub maps: Vec<String>,
    /// The fonts to try first for the board and for the command line: empty for the usual ones. And the
    /// board's text size in pixels, which everything else grows or shrinks with.
    pub font: String,
    pub mono_font: String,
    pub font_size: f64,
    /// The colour theme's name, and the colours set on top of it, each by its name.
    pub theme: String,
    pub colors: Vec<(String, String)>,
}

pub const DEFAULT: &str = r#"" Config: one command a line. Typing one after : keeps it here. Save it empty to reset.

" Keys: vim or standard. Bind your own with map, nmap, vmap and unmap:
"   map H move-left
" Typing a number first gives a count: 3j, 5dd, 2p, 4G.
keys vim

" Text: its size in pixels, and the fonts to try first for the board and for the command line:
"   font Inter
"   mono-font JetBrains Mono
font-size 14

" Colours: a theme, and any of its colours set to another.
"   theme system | light | dark | solarized-light | solarized-dark | gruvbox-dark | nord |
"         catppuccin-mocha | tokyo-night
"   color accent #ff8800
" The colours the board uses: bg surface text muted accent selection search border
theme system
"#;

/// The size the board's text is drawn at unless a config says another.
pub const FONT_SIZE: f64 = 14.0;

/// A line of a config in parts, each with what it is. Together the parts are the whole line.
pub fn paint(line: &str) -> Vec<(Paint, &str)> {
    modeline::rc::paint(line, KEYED)
}

/// The config with `command` kept in it: in place of the command that set the same thing, or at the end.
pub fn keep(text: &str, command: &str) -> String {
    modeline::rc::keep(text, command, KEYED)
}

/// Reads a config. `binds` says what's wrong with a `map` or `unmap` line, if anything.
pub fn parse(text: &str, binds: impl Fn(&str) -> Result<(), String>) -> Result<Rc, String> {
    let mut rc = Rc { standard: false, maps: Vec::new(), font: String::new(), mono_font: String::new(), font_size: FONT_SIZE, theme: "system".into(), colors: Vec::new() };
    for (n, command) in commands(text) {
        let err = |msg: String| format!("line {n}: {msg}");
        let (name, rest) = command.split_once(' ').map_or((command.as_str(), ""), |(name, rest)| (name, rest.trim()));
        match name {
            "keys" if rest == "vim" || rest == "standard" => rc.standard = rest == "standard",
            "keys" => return Err(err("say `keys vim` or `keys standard`".into())),
            "theme" if modeline::theme::names().contains(&rest) => rc.theme = rest.to_string(),
            "theme" => return Err(err(format!("say `theme` and one of: {}", modeline::theme::names().join(", ")))),
            "color" => {
                let (color, hex) = rest.split_once(' ').map_or((rest, ""), |(color, hex)| (color, hex.trim()));
                modeline::theme::check_color(color, hex).map_err(err)?;
                rc.colors.retain(|(set, _)| set != color);
                rc.colors.push((color.to_string(), hex.to_string()));
            }
            "font" => rc.font = rest.to_string(),
            "mono-font" => rc.mono_font = rest.to_string(),
            "font-size" => rc.font_size = rest.parse().ok().filter(|px| (8.0..=32.0).contains(px)).ok_or_else(|| err("say `font-size <pixels>`, from 8 to 32".into()))?,
            _ if name.ends_with("map") => {
                binds(&command).map_err(err)?;
                rc.maps.push(command);
            }
            _ => return Err(err(format!("`{name}` isn't something a config sets"))),
        }
    }
    Ok(rc)
}

/// The bindings a keymap came with before there was a config: it was saved whole, these and your own.
const OLD_KEYMAP: &str = "map h select_left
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
vmap y yank";

/// What a keymap saved before there was a config comes to as a config's lines: an `unmap` for each binding
/// it came with that you took out, then the bindings you added. `now` are the bindings keys come with now, and
/// `binds` says what's wrong with a line, if anything: a line that no longer reads is left behind.
pub fn carried(old: &str, now: &str, binds: impl Fn(&str) -> Result<(), String>) -> Vec<String> {
    let words = |line: &str| line.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    let lines = |text: &str| text.lines().map(words).filter(|line| line.first().is_some_and(|name| name.ends_with("map"))).collect::<Vec<_>>();
    let (came_with, yours, now) = (lines(OLD_KEYMAP), lines(old), lines(now));
    let gone = came_with.iter().filter(|line| !yours.contains(line) && now.iter().any(|kept| kept[..2] == line[..2]));
    let unmaps = gone.map(|line| format!("{} {}", line[0].replace("map", "unmap"), line[1]));
    let added = yours.iter().filter(|line| !came_with.contains(line)).map(|line| line.join(" "));
    unmaps.chain(added).filter(|line| binds(line).is_ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap;

    #[test]
    fn the_usual_config_reads() {
        let rc = parse(DEFAULT, keymap::check).unwrap();
        assert_eq!((rc.standard, rc.font_size, rc.theme.as_str()), (false, FONT_SIZE, "system"));
        assert_eq!(parse("font-size 99", keymap::check), Err("line 1: say `font-size <pixels>`, from 8 to 32".into()));
        assert_eq!(parse("\" mine\nmap H move_left\n", keymap::check).unwrap().maps, ["map H move_left"]);
        assert!(parse("map H fly", keymap::check).is_err());
    }

    #[test]
    fn a_command_takes_the_place_of_the_one_before() {
        let text = keep(DEFAULT, "theme nord");
        assert!(text.contains("\ntheme nord\n") && !text.contains("theme system\n"));
        assert_eq!(keep("map H move-left\n", "map H move-right"), "map H move-right\n");
    }

    #[test]
    fn an_old_keymap_carries_over_what_you_changed() {
        let carry = |old: &str| carried(old, keymap::DEFAULT, keymap::check);
        assert!(carry(OLD_KEYMAP).is_empty(), "the keymap as it came changes nothing");
        // Comments and gaps are no change either, and nor is the way to the old keymap editor.
        let yours = format!("\" mine\n\n{}\nmap H move_left\nnmap <Space> insert_below\nmap gk edit_keymap\n", OLD_KEYMAP.replace("nmap x delete\n", "").replace("map ? help\n", ""));
        assert_eq!(carry(&yours), ["nunmap x", "map H move_left", "nmap <Space> insert_below", "map gk edit_keymap"]);
        assert_eq!(carry(&format!("{OLD_KEYMAP}\nmap H fly\nmap L move_right")), ["map L move_right"], "a line that no longer reads is left behind");
    }
}
