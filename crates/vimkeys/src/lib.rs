//! What the vim-style apps share: keymaps, key sequences and undo.
//! A keymap is `map <keys> <action>` lines. Apps bring their own action type and say what each action is called.

mod history;

pub use history::History;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Normal,
    Visual,
}

/// A key is one token: a printable character ("g", "G", "<") or bracketed notation ("<C-r>", "<CR>").
pub type Keys = Vec<String>;

#[derive(Debug)]
struct Binding<A> {
    keys: Keys,
    normal: bool,
    visual: bool,
    action: A,
}

impl<A> Binding<A> {
    fn applies(&self, mode: Mode) -> bool {
        match mode {
            Mode::Normal => self.normal,
            Mode::Visual => self.visual,
        }
    }
}

/// An action with its config name and help text. A table of these, in help-panel order, can define an app's actions.
pub type ActionInfo<A> = (A, &'static str, &'static str);

/// The action called `name` in a table of them, for `parse`.
pub fn named<A: Copy>(actions: &[ActionInfo<A>], name: &str) -> Option<A> {
    actions.iter().find(|(_, n, _)| *n == name).map(|a| a.0)
}

#[derive(Debug)]
pub struct Keymap<A> {
    bindings: Vec<Binding<A>>,
}

impl<A: Copy + PartialEq> Keymap<A> {
    /// The action bound to exactly `seq`.
    pub fn exact(&self, mode: Mode, seq: &[String]) -> Option<A> {
        self.bindings.iter().find(|b| b.applies(mode) && b.keys == seq).map(|b| b.action)
    }

    /// Whether some longer binding starts with `seq`.
    pub fn is_prefix(&self, mode: Mode, seq: &[String]) -> bool {
        self.bindings.iter().any(|b| b.applies(mode) && b.keys.len() > seq.len() && b.keys.starts_with(seq))
    }

    pub fn matches_any(&self, mode: Mode, seq: &[String]) -> bool {
        self.exact(mode, seq).is_some() || self.is_prefix(mode, seq)
    }

    pub fn binds(&self, mode: Mode, action: A) -> bool {
        self.bindings.iter().any(|b| b.applies(mode) && b.action == action)
    }

    /// The key sequences bound to `action` in `mode`, like "dd", in the keymap's order.
    pub fn keys(&self, mode: Mode, action: A) -> Vec<String> {
        self.bindings.iter().filter(|b| b.applies(mode) && b.action == action).map(|b| b.keys.concat()).collect()
    }

    /// (keys, description) rows for each of `actions` bound in `mode`.
    pub fn help(&self, mode: Mode, actions: &[ActionInfo<A>]) -> Vec<(String, &'static str)> {
        actions
            .iter()
            .filter_map(|&(action, _, help)| {
                let keys: Vec<String> = self
                    .bindings
                    .iter()
                    .filter(|b| b.applies(mode) && b.action == action)
                    .map(|b| b.keys.concat())
                    .collect();
                (!keys.is_empty()).then(|| (keys.join(" "), help))
            })
            .collect()
    }
}

/// What's typed so far of an unfinished key sequence, and the count typed before it.
#[derive(Debug, Default)]
pub struct Typed {
    keys: Keys,
    count: Option<usize>,
}

/// What a key came to.
#[derive(Debug, PartialEq)]
pub enum Fed<A> {
    /// The keymap has no use for it.
    Unused,
    /// It's part of a count, or it cancelled what was typed.
    Used,
    /// It may be a whole sequence or the start of a longer one: the next key, or `Typed::timeout`, decides.
    Wait,
    /// Run this action, with the count typed before it.
    Run(A, Option<usize>),
    /// The keys before this one were a whole sequence: run it, then feed this key again.
    Broke(A, Option<usize>),
}

impl Typed {
    /// Takes a key like vim does: a sequence runs once it matches a binding that no longer binding extends.
    pub fn feed<A: Copy + PartialEq>(&mut self, keymap: &Keymap<A>, mode: Mode, key: &str) -> Fed<A> {
        if key == "<Esc>" && (!self.keys.is_empty() || self.count.is_some()) {
            *self = Typed::default();
            return Fed::Used;
        }
        // A count before a command, like 3j. A leading 0 is a key, not a count.
        let digit = key.parse::<usize>().ok().filter(|&d| self.keys.is_empty() && (d > 0 || self.count.is_some()));
        if let Some(d) = digit {
            self.count = Some(self.count.unwrap_or(0).saturating_mul(10).saturating_add(d));
            return Fed::Used;
        }
        // An unbound capital letter acts as its lowercase one, so R works like r.
        let after = |key: &str| [self.keys.as_slice(), &[key.to_string()]].concat();
        let lower = key.to_lowercase();
        let key = if key.chars().count() == 1 && lower != key && !keymap.matches_any(mode, &after(key)) { lower } else { key.to_string() };
        let mut seq = after(&key);
        if !keymap.matches_any(mode, &seq) {
            // The sequence broke off. What was typed runs if it was complete, and this key starts over.
            let whole = keymap.exact(mode, &self.keys);
            self.keys.clear();
            if let Some(action) = whole {
                return Fed::Broke(action, self.count.take());
            }
            seq = vec![key];
        }
        self.keys.clear();
        if !keymap.matches_any(mode, &seq) {
            self.count = None;
            return Fed::Unused;
        }
        match keymap.exact(mode, &seq) {
            Some(action) if !keymap.is_prefix(mode, &seq) => Fed::Run(action, self.count.take()),
            _ => {
                self.keys = seq;
                Fed::Wait
            }
        }
    }

    /// The wait for a longer sequence is over: what was typed runs, if it's a whole sequence.
    pub fn timeout<A: Copy + PartialEq>(&mut self, keymap: &Keymap<A>, mode: Mode) -> Option<(A, Option<usize>)> {
        let typed = std::mem::take(self);
        keymap.exact(mode, &typed.keys).map(|action| (action, typed.count))
    }

    /// What's typed so far, to show: the count, then the keys.
    pub fn shown(&self) -> String {
        format!("{}{}", self.count.map(|n| n.to_string()).unwrap_or_default(), self.keys.concat())
    }
}

/// Parses a keymap. `named` gives the action a name stands for.
pub fn parse<A: Copy + PartialEq>(text: &str, named: impl Fn(&str) -> Option<A>) -> Result<Keymap<A>, String> {
    let mut bindings: Vec<Binding<A>> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('"') {
            continue;
        }
        let err = |msg: String| format!("line {}: {msg}", n + 1);
        let parts: Vec<&str> = line.split_whitespace().collect();
        let modes = |cmd: &str| match cmd.trim_end_matches("noremap").trim_end_matches("unmap").trim_end_matches("map") {
            "" => Some((true, true)),
            "n" => Some((true, false)),
            "v" | "x" => Some((false, true)),
            _ => None,
        };
        // Either way, the keys stop doing what they did in those modes.
        let (cmd, keys, action) = match parts[..] {
            [cmd, keys, action] if !cmd.ends_with("unmap") => (cmd, keys, Some(action)),
            [cmd, keys] if cmd.ends_with("unmap") => (cmd, keys, None),
            _ => return Err(err("expected `map <keys> <action>` or `unmap <keys>`".into())),
        };
        let (normal, visual) = modes(cmd).ok_or_else(|| err(format!("unknown command `{cmd}`")))?;
        let keys = parse_keys(keys);
        for b in bindings.iter_mut().filter(|b| b.keys == keys) {
            b.normal &= !normal;
            b.visual &= !visual;
        }
        bindings.retain(|b| b.normal || b.visual);
        if let Some(action) = action {
            let action = named(action).ok_or_else(|| err(format!("unknown action `{action}`")))?;
            bindings.push(Binding { keys, normal, visual, action });
        }
    }
    Ok(Keymap { bindings })
}

/// Splits "gg<C-r><lt>" into ["g", "g", "<C-r>", "<"]. A `<` that doesn't start valid notation is literal.
pub fn parse_keys(s: &str) -> Keys {
    let mut keys = Vec::new();
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        if let Some(end) = rest.find('>').filter(|_| c == '<') {
            if let Some(key) = notation(&rest[1..end]) {
                keys.push(key);
                rest = &rest[end + 1..];
                continue;
            }
        }
        keys.push(c.to_string());
        rest = &rest[c.len_utf8()..];
    }
    keys
}

/// The key token for a browser keydown, or None for keys that are only modifiers.
pub fn event_key(key: &str, ctrl: bool, alt: bool, meta: bool, shift: bool) -> Option<String> {
    let base = match key {
        "Enter" => "CR",
        "Escape" => "Esc",
        " " => "Space",
        "Tab" => "Tab",
        "Backspace" => "BS",
        "Delete" => "Del",
        "ArrowUp" => "Up",
        "ArrowDown" => "Down",
        "ArrowLeft" => "Left",
        "ArrowRight" => "Right",
        k if k.chars().count() == 1 => k,
        _ => return None,
    };
    Some(token(ctrl, alt, meta, shift, base))
}

/// Key sequence `keys` in vim notation, spelled the way keyboards are labelled: "<C-r>" is "Ctrl+r", "O" is
/// "Shift+O" and "<CR>" is "Enter". Plain sequences like "dd" stay as they are.
pub fn spelled(keys: &str) -> String {
    let mut rest = keys;
    let mut parts = Vec::new();
    while let Some(first) = rest.chars().next() {
        let special = rest.strip_prefix('<').and_then(|inner| inner.split_once('>')).filter(|(name, _)| !name.is_empty());
        let (part, after) = match special {
            Some((name, after)) => {
                let (mods, key) = name.rsplit_once('-').map_or(("", name), |(mods, key)| (mods, key));
                let mods = mods.split('-').filter(|m| !m.is_empty()).map(|m| match m {
                    "C" => "Ctrl+",
                    "A" => "Alt+",
                    "D" => "Cmd+",
                    _ => "Shift+",
                });
                let key = match key {
                    "CR" => "Enter",
                    "BS" => "Backspace",
                    "Del" => "Delete",
                    "lt" => "<",
                    "Left" => "←",
                    "Right" => "→",
                    "Up" => "↑",
                    "Down" => "↓",
                    key => key,
                };
                // A letter with a modifier reads as its key cap: Ctrl+Z.
                let mods: String = mods.collect();
                let key = if mods.is_empty() || key.chars().count() > 1 { key.to_string() } else { key.to_uppercase() };
                (mods + &key, after)
            }
            None if first.is_ascii_uppercase() => (format!("Shift+{first}"), &rest[1..]),
            None => (first.to_string(), &rest[first.len_utf8()..]),
        };
        parts.push(part);
        rest = after;
    }
    // Keys spelled out need room between them.
    let plain = parts.iter().all(|p| p.chars().count() == 1);
    parts.join(if plain { "" } else { " " })
}

/// Parses the inside of `<...>`, e.g. "C-r" or "cr".
fn notation(inner: &str) -> Option<String> {
    let (mut ctrl, mut alt, mut meta, mut shift) = (false, false, false, false);
    let mut name = inner;
    while name.len() > 2 && name.as_bytes()[1] == b'-' {
        match name.as_bytes()[0].to_ascii_uppercase() {
            b'C' => ctrl = true,
            b'A' | b'M' => alt = true,
            b'D' => meta = true,
            b'S' => shift = true,
            _ => return None,
        }
        name = &name[2..];
    }
    let base = match name.to_ascii_lowercase().as_str() {
        "cr" | "enter" | "return" => "CR",
        "esc" => "Esc",
        "space" => "Space",
        "tab" => "Tab",
        "bs" => "BS",
        "del" => "Del",
        "up" => "Up",
        "down" => "Down",
        "left" => "Left",
        "right" => "Right",
        "lt" => "<",
        _ if name.chars().count() == 1 && (ctrl || alt || meta) => name,
        _ => return None,
    };
    Some(token(ctrl, alt, meta, shift, base))
}

/// The canonical token, shared by parsing and keyboard events so the two compare equal.
fn token(ctrl: bool, alt: bool, meta: bool, shift: bool, base: &str) -> String {
    let named = base.chars().count() > 1;
    // Shift is already part of a printed character ("G", "?").
    let shift = shift && named;
    if !named && !(ctrl || alt || meta) {
        return base.to_string();
    }
    let base = if named { base.to_string() } else { base.to_lowercase() };
    let flag = |on: bool, s: &'static str| if on { s } else { "" };
    format!("<{}{}{}{}{base}>", flag(ctrl, "C-"), flag(alt, "A-"), flag(meta, "D-"), flag(shift, "S-"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Act {
        First,
        Last,
        Undo,
        Redo,
    }

    const ACTS: &[ActionInfo<Act>] =
        &[(Act::First, "first", "first"), (Act::Last, "last", "last"), (Act::Undo, "undo", "undo"), (Act::Redo, "redo", "redo")];

    fn keys(s: &str) -> Keys {
        parse_keys(s)
    }

    fn parse(text: &str) -> Result<Keymap<Act>, String> {
        super::parse(text, |name| named(ACTS, name))
    }

    #[test]
    fn parses_vim_notation() {
        assert_eq!(keys("gg<C-R><lt><cr>"), ["g", "g", "<C-r>", "<", "<CR>"]);
        assert_eq!(keys("<x>"), ["<", "x", ">"]);
    }

    #[test]
    fn events_match_notation() {
        assert_eq!(event_key("R", true, false, false, true), Some("<C-r>".into()));
        assert_eq!(event_key("G", false, false, false, true), Some("G".into()));
        assert_eq!(event_key("Tab", false, false, false, true), Some("<S-Tab>".into()));
        assert_eq!(event_key("Escape", false, false, false, false), Some("<Esc>".into()));
        assert_eq!(event_key("Shift", false, false, false, true), None);
    }

    #[test]
    fn spells_keys_like_a_keyboard() {
        let spelled: Vec<String> = ["dd", "<C-r>", "O", "gO", "<CR>", "<Space>h", "<S-Tab>", "]f", "<lt>"].iter().map(|k| spelled(k)).collect();
        assert_eq!(spelled, ["dd", "Ctrl+R", "Shift+O", "g Shift+O", "Enter", "Space h", "Shift+Tab", "]f", "<"]);
    }

    #[test]
    fn sequences_resolve_by_prefix() {
        let map = parse("map g first\nmap gx last").unwrap();
        assert_eq!(map.exact(Mode::Normal, &keys("g")), Some(Act::First));
        assert!(map.is_prefix(Mode::Normal, &keys("g")));
        assert!(!map.matches_any(Mode::Normal, &keys("gy")));
    }

    #[test]
    fn keys_run_once_no_longer_sequence_can_follow() {
        let map = parse("map g first\nmap gx last\nmap u undo").unwrap();
        let mut typed = Typed::default();
        let mut feed = |key: &str| typed.feed(&map, Mode::Normal, key);
        assert_eq!([feed("3"), feed("u")], [Fed::Used, Fed::Run(Act::Undo, Some(3))], "a count goes with the action");
        assert_eq!([feed("g"), feed("x")], [Fed::Wait, Fed::Run(Act::Last, None)]);
        assert_eq!([feed("g"), feed("u"), feed("u")], [Fed::Wait, Fed::Broke(Act::First, None), Fed::Run(Act::Undo, None)], "g ran, then u starts over");
        assert_eq!([feed("U"), feed("z")], [Fed::Run(Act::Undo, None), Fed::Unused], "an unbound capital is its lowercase");
        assert_eq!([feed("2"), feed("g"), feed("<Esc>")], [Fed::Used, Fed::Wait, Fed::Used]);
        assert_eq!(typed.shown(), "", "Esc drops what was typed");
        typed.feed(&map, Mode::Normal, "g");
        assert_eq!(typed.timeout(&map, Mode::Normal), Some((Act::First, None)));
    }

    #[test]
    fn later_lines_override_per_mode() {
        let map = parse("map x undo\nvmap x redo").unwrap();
        assert_eq!(map.exact(Mode::Normal, &keys("x")), Some(Act::Undo));
        assert_eq!(map.exact(Mode::Visual, &keys("x")), Some(Act::Redo));
    }

    #[test]
    fn unmap_takes_a_binding_away() {
        let map = parse("map x undo\nmap g first\nnunmap x\nunmap g").unwrap();
        assert_eq!(map.exact(Mode::Normal, &keys("x")), None);
        assert_eq!(map.exact(Mode::Visual, &keys("x")), Some(Act::Undo));
        assert!(!map.matches_any(Mode::Visual, &keys("g")));
        assert!(parse("unmap x undo").is_err());
    }

    #[test]
    fn rejects_bad_lines() {
        assert!(parse("map x fly").unwrap_err().starts_with("line 1"));
        assert!(parse("map x").is_err());
    }
}
