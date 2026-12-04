//! How a command line finds commands: by name, by what's typed so far, and what follows a name. Pure.
//! Apps bring their own table of commands.

/// What a command takes after its name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Takes {
    /// A count, like `:down 3`, or nothing: what keys mostly do, to the cursor's row.
    Count,
    Nothing,
    /// Text it can do without, like a message.
    Text,
    /// Text it needs. From a key or the menu, it opens the command line to ask for it.
    Asks,
}

/// Something an app can do, by name: its `Action`, and the `Scope` (a screen) it does it on.
pub struct Command<Action: 'static, Scope: 'static> {
    pub action: Action,
    pub name: &'static str,
    /// Other names it answers to, like `w` for write, and names it had before.
    pub aliases: &'static [&'static str],
    pub about: &'static str,
    /// What it takes after its name, each part a word: `<keys> <command>`. What's in [ ] can be left out.
    pub args: &'static str,
    /// The one screen it does something on, or None for all of them.
    pub scope: Option<Scope>,
    pub takes: Takes,
    /// Whether it's something you'd press a key for, not type: the command line lists it only by its whole name.
    pub keyed: bool,
}

impl<Action: Copy, Scope: Copy> Command<Action, Scope> {
    /// A command that takes a count, on every screen. The rest say how it differs.
    pub const fn new(action: Action, name: &'static str, about: &'static str) -> Self {
        Command { action, name, aliases: &[], about, args: "", scope: None, takes: Takes::Count, keyed: false }
    }

    pub const fn also(mut self, aliases: &'static [&'static str]) -> Self {
        self.aliases = aliases;
        self
    }

    pub const fn on(mut self, scope: Scope) -> Self {
        self.scope = Some(scope);
        self
    }

    pub const fn args(mut self, args: &'static str) -> Self {
        self.args = args;
        self
    }

    pub const fn keyed(mut self) -> Self {
        self.keyed = true;
        self
    }

    pub const fn plain(mut self) -> Self {
        self.takes = Takes::Nothing;
        self
    }

    pub const fn text(mut self) -> Self {
        self.takes = Takes::Text;
        self
    }

    pub const fn asks(mut self) -> Self {
        self.takes = Takes::Asks;
        self
    }
}

impl<Action, Scope: PartialEq> Command<Action, Scope> {
    /// Whether it does something on the screen `scope`.
    pub fn fits(&self, scope: Scope) -> bool {
        self.scope.as_ref().is_none_or(|own| *own == scope)
    }
}

/// Which of a command's `args` is being typed, given the `rest` of the line after its name. A title can be
/// several words in quotes, and the last part takes all that's left.
pub fn arg_at(args: &str, rest: &str) -> usize {
    let mut quoted = false;
    let ended = rest.chars().filter(|&c| {
        quoted ^= c == '"';
        c == ' ' && !quoted
    });
    ended.count().min(args.split(' ').count().saturating_sub(1))
}

/// `name` with its words apart: `fold open` is also written fold-open, as keymaps do, and was once fold_open.
fn spelled(name: &str) -> String {
    name.replace(['_', '-'], " ")
}

/// The command called `name`, or that answers to it.
pub fn named<A, S>(table: &'static [Command<A, S>], name: &str) -> Option<&'static Command<A, S>> {
    let name = spelled(name);
    table.iter().find(|c| std::iter::once(c.name).chain(c.aliases.iter().copied()).any(|n| spelled(n) == name))
}

/// The command a line starts with, and what follows it. A subcommand is two words, like `fold open`.
pub fn split<'l, A, S>(table: &'static [Command<A, S>], line: &'l str) -> Option<(&'static Command<A, S>, Option<&'l str>)> {
    let line = line.trim_start();
    let mut ends = line.match_indices(' ').map(|(i, _)| i).chain([line.len()]);
    let (one, two) = (ends.next()?, ends.next());
    let sub = two.and_then(|end| Some((named(table, &line[..end]).filter(|c| c.name.contains(' '))?, end)));
    let (command, end) = sub.or_else(|| Some((named(table, &line[..one])?, one)))?;
    Some((command, line.get(end + 1..).map(str::trim)))
}

/// The subcommands of the command called `head`, each with its own word: `open` for `fold open`.
pub fn subs<A, S>(table: &'static [Command<A, S>], head: &str) -> impl Iterator<Item = (&'static str, &'static Command<A, S>)> {
    let head = named(table, head).map_or("", |c| c.name);
    table.iter().filter_map(move |c| Some((c.name.strip_prefix(head)?.strip_prefix(' ')?, c))).filter(move |_| !head.is_empty())
}


/// The command that does `action`.
pub fn of<A: PartialEq, S>(table: &'static [Command<A, S>], action: A) -> &'static Command<A, S> {
    table.iter().find(|c| c.action == action).expect("every action is a command")
}

/// The commands that fit what's typed so far, best first: by name, then by what they do. Commands for another
/// screen than `scope` are left out, unless named in full. So are ones you'd press a key for, and subcommands, until the command they're
/// under is typed in full or they're found when it isn't.
pub fn matching<A, S: PartialEq + Copy>(table: &'static [Command<A, S>], typed: &str, scope: S) -> Vec<&'static Command<A, S>> {
    let typed = spelled(&typed.to_lowercase());
    // Past a command that has subcommands, only their names count.
    let sub = typed.split_once(' ').is_some_and(|(head, _)| subs(table, head).next().is_some());
    let rank = |c: &Command<A, S>| {
        let names = || std::iter::once(c.name).chain(c.aliases.iter().copied());
        match () {
            _ if names().any(|n| spelled(n) == typed) => Some(0),
            _ if c.keyed || !c.fits(scope) => None,
            _ if c.name.split_once(' ').is_some_and(|(head, _)| typed.is_empty() || (head.contains(&typed) && head != typed)) => None,
            _ if c.name.starts_with(&typed) => Some(1),
            _ if c.name.contains(&typed) => Some(2),
            _ if !sub && c.about.to_lowercase().contains(&typed) => Some(3),
            _ => None,
        }
    };
    let mut found: Vec<(u8, &Command<A, S>)> = table.iter().filter_map(|c| Some((rank(c)?, c))).collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, c)| c).collect()
}

/// What's wrong with one `map` or `unmap` line of a config, if anything.
pub fn check_map<A: Copy + PartialEq, S>(table: &'static [Command<A, S>], line: &str) -> Result<(), String> {
    let read = vimkeys::parse(line, |name| named(table, name).map(|c| c.action));
    read.map(drop).map_err(|e| e.trim_start_matches("line 1: ").to_string())
}

/// Parses a keymap into one for each of two `screens`. A binding to a command only the other screen has is
/// left out, so a key can do one thing on each. Both must bind `command`, the command line, in normal mode,
/// since that's where the config is edited from.
pub fn keymaps<A: Copy + PartialEq, S: Copy + PartialEq>(table: &'static [Command<A, S>], text: &str, screens: [S; 2], command: A) -> Result<(vimkeys::Keymap<A>, vimkeys::Keymap<A>), String> {
    let on = |scope: S| {
        let here = |line: &&str| line.split_whitespace().nth(2).and_then(|name| named(table, name)).is_none_or(|c| c.fits(scope));
        // A line left out stays as an empty one, so errors still name the right line.
        let lines: Vec<&str> = text.lines().map(|line| Some(line).filter(here).unwrap_or_default()).collect();
        let map = vimkeys::parse(&lines.join("\n"), |name| named(table, name).map(|c| c.action))?;
        if !map.binds(vimkeys::Mode::Normal, command) {
            return Err("bind command in normal mode, or you can't get back here".to_string());
        }
        Ok(map)
    };
    Ok((on(screens[0])?, on(screens[1])?))
}
