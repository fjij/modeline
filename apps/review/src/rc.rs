//! Your config: a file of commands, each of which can also be typed on the command line. Pure.

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub title: String,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// Your notifications, grouped by why you got them.
    Notifications,
    /// The open PRs a GitHub search finds.
    Search(String),
}

/// What the config comes to.
#[derive(Clone, Debug, PartialEq)]
pub struct Rc {
    /// The inbox's sections, top to bottom.
    pub sections: Vec<Section>,
    /// Whether keys are the standard ones, not vim's.
    pub standard: bool,
    /// The `map` and `unmap` lines, in order: bindings on top of the ones the keys come with.
    pub maps: Vec<String>,
    /// Whether PR timelines show events besides comments and reviews, whether PRs show the file tree, and
    /// whether only the files you own show and count.
    pub activity: bool,
    pub tree: bool,
    pub owned_only: bool,
    /// Whether the inbox shows one section at a time, picked from tabs.
    pub tabs: bool,
    /// The fonts to try first for prose and for code: empty for the usual ones. And prose's size in pixels,
    /// which everything else grows or shrinks with.
    pub font: String,
    pub mono_font: String,
    pub font_size: f64,
    /// The colour theme's name, and the colours set on top of it, each by its name.
    pub theme: String,
    pub colors: Vec<(String, String)>,
}

pub const DEFAULT: &str = r#"" Config: one command a line. Typing one after : keeps it here.
" A line that starts with \ carries on the line before. Save it empty to reset.

" Inbox sections: section <title> <GitHub search>
" The search `notifications` lists your notifications.
section "Needs my review" is:pr is:open -is:draft user-review-requested:@me
section "My PRs" is:pr is:open author:@me
section Notifications notifications

" Keys: vim or standard. Bind your own with map, nmap, vmap and unmap:
"   map ga approve
keys vim

" What shows: timeline events, the file tree, and only files you own.
activity on
tree on
owned-only off
" And the inbox's sections as tabs, one at a time:
"   tabs on

" Text: its size in pixels, and the fonts to try first for prose and for code:
"   font Inter
"   mono-font JetBrains Mono
font-size 13

" Colours: a theme, and any of its colours set to another.
"   theme system | light | dark | solarized-light | solarized-dark | gruvbox-dark | nord |
"         catppuccin-mocha | tokyo-night
"   color accent #ff8800
" The colours: bg surface text muted accent selection cursor search border add del hunk good bad wait
" merged on-fill, and for code: keyword string comment number type function
theme system
"#;

/// The size prose is drawn at unless a config says another.
pub const FONT_SIZE: f64 = 13.0;

pub use modeline::rc::Paint;
use modeline::rc::{commands, titled};

/// A line of a config in parts, each with what it is. Together the parts are the whole line.
pub fn paint(line: &str) -> Vec<(Paint, &str)> {
    modeline::rc::paint(line, &["section", "color"])
}

/// Reads a config. `binds` says what's wrong with a `map` or `unmap` line, if anything.
pub fn parse(text: &str, binds: impl Fn(&str) -> Result<(), String>) -> Result<Rc, String> {
    let mut rc = Rc { sections: Vec::new(), standard: false, maps: Vec::new(), activity: true, tree: true, owned_only: false, tabs: false, font: String::new(), mono_font: String::new(), font_size: FONT_SIZE, theme: "system".into(), colors: Vec::new() };
    for (n, command) in commands(text) {
        let err = |msg: String| format!("line {n}: {msg}");
        let (name, rest) = command.split_once(' ').map_or((command.as_str(), ""), |(name, rest)| (name, rest.trim()));
        let on = || match rest {
            "on" => Ok(true),
            "off" => Ok(false),
            _ => Err(err(format!("say `{name} on` or `{name} off`"))),
        };
        match name {
            "section" => {
                let (title, search) = titled(rest).ok_or_else(|| err("expected `section <title> <search>`".into()))?;
                let source = if search == "notifications" { Source::Notifications } else { Source::Search(search.to_string()) };
                let section = Section { title: title.to_string(), source };
                match rc.sections.iter_mut().find(|s| s.title == title) {
                    Some(same) => *same = section,
                    None => rc.sections.push(section),
                }
            }
            "keys" => {
                rc.standard = match rest {
                    "vim" => false,
                    "standard" => true,
                    _ => return Err(err("say `keys vim` or `keys standard`".into())),
                }
            }
            "activity" => rc.activity = on()?,
            "tree" => rc.tree = on()?,
            "tabs" => rc.tabs = on()?,
            "owned-only" => rc.owned_only = on()?,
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
    // An inbox needs sections: with none of its own, a config gets the usual ones.
    if rc.sections.is_empty() {
        rc.sections = parse(DEFAULT, binds)?.sections;
    }
    Ok(rc)
}

/// The config with `command` kept in it: in place of the command that set the same thing, or at the end.
pub fn keep(text: &str, command: &str) -> String {
    modeline::rc::keep(text, command, &["section", "color"])
}

/// The config with its sections spelled out: one that has none of its own gets the usual ones, so they can
/// be moved.
pub fn with_sections(text: &str) -> String {
    if commands(text).iter().any(|(_, command)| command.starts_with("section ")) {
        return text.to_string();
    }
    let usual: Vec<String> = commands(DEFAULT).into_iter().map(|(_, command)| command).filter(|command| command.starts_with("section ")).collect();
    format!("{}\n{}\n", text.trim_end(), usual.join("\n"))
}

/// The config with the section called `title` moved `by` places among the sections.
pub fn moved(text: &str, title: &str, by: isize) -> String {
    modeline::rc::moved(&with_sections(text), "section", title, by)
}

/// The config for settings saved the way they were before there was one: `sections` in their own format,
/// a whole `keymap`, and the rest as flags.
pub fn migrated(sections: Option<&str>, keymap: Option<&str>, standard: bool, activity: bool, owned_only: bool) -> String {
    // `section <title>`, then its search on the lines under it.
    let old: Vec<(String, String)> = sections.into_iter().flat_map(str::lines).map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('"')).fold(
        Vec::new(),
        |mut found, line| {
            match (line.strip_prefix("section "), found.last_mut()) {
                (Some(title), _) => found.push((title.trim().to_string(), String::new())),
                (None, Some((_, search))) => *search = format!("{search} {line}").trim().to_string(),
                (None, None) => {}
            }
            found
        },
    );
    let mut lines: Vec<String> = DEFAULT.lines().map(str::to_string).collect();
    if !old.is_empty() {
        let at = lines.iter().position(|l| l.starts_with("section ")).unwrap_or(lines.len());
        lines.retain(|l| !l.starts_with("section "));
        lines.splice(at..at, old.iter().map(|(title, search)| format!("section \"{title}\" {search}")));
    }
    let binds = keymap.into_iter().flat_map(str::lines).map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('"'));
    let text = lines.into_iter().chain(binds.map(str::to_string)).collect::<Vec<_>>().join("\n") + "\n";
    let on = |on: bool| if on { "on" } else { "off" };
    let flags = [format!("keys {}", if standard { "standard" } else { "vim" }), format!("activity {}", on(activity)), format!("owned-only {}", on(owned_only))];
    flags.iter().fold(text, |text, flag| keep(&text, flag))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Rc, String> {
        parse(text, |line| if line.contains("fly") { Err("unknown action `fly`".into()) } else { Ok(()) })
    }

    #[test]
    fn reads_each_kind_of_command() {
        let rc = read(DEFAULT).unwrap();
        let titles: Vec<&str> = rc.sections.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["Needs my review", "My PRs", "Notifications"]);
        assert_eq!(rc.sections[2].source, Source::Notifications);
        assert!(!rc.standard && rc.activity && rc.tree && !rc.owned_only && rc.maps.is_empty());

        let rc = read("section Mine is:pr\n  \\ author:@me\nkeys standard\nmap ga approve\nnunmap x\ntree off\n").unwrap();
        assert_eq!(rc.sections, [Section { title: "Mine".into(), source: Source::Search("is:pr author:@me".into()) }]);
        assert_eq!(rc.maps, ["map ga approve", "nunmap x"]);
        assert!(rc.standard && !rc.tree);
        let rc = read("font Inter\nmono-font JetBrains Mono\nfont-size 15\n").unwrap();
        assert_eq!((rc.font.as_str(), rc.mono_font.as_str(), rc.font_size), ("Inter", "JetBrains Mono", 15.0));
        assert_eq!(read("keys vim\n").unwrap().sections.len(), 3, "no sections of its own means the usual ones");
    }

    #[test]
    fn paints_each_part_of_a_line() {
        let kinds = |line| paint(line).into_iter().filter(|(_, text)| !text.trim().is_empty()).collect::<Vec<_>>();
        assert_eq!(kinds("  \" a comment"), [(Paint::Comment, "\" a comment")]);
        assert_eq!(kinds("nmap ]f next-file"), [(Paint::Command, "nmap"), (Paint::Keys, "]f"), (Paint::Plain, " next-file")]);
        assert_eq!(kinds("section \"My PRs\" is:pr"), [(Paint::Command, "section"), (Paint::Title, "\"My PRs\""), (Paint::Plain, " is:pr")]);
        assert_eq!(kinds("section Inbox notifications"), [(Paint::Command, "section"), (Paint::Title, "Inbox"), (Paint::Plain, " notifications")]);
        assert_eq!(kinds("  \\ author:@me"), [(Paint::Command, "\\"), (Paint::Plain, " author:@me")]);
        assert_eq!(kinds("keys vim"), [(Paint::Command, "keys"), (Paint::Plain, "vim")]);
        for line in DEFAULT.lines().chain(["section \"open", "map", "  ", "unmap  x "]) {
            assert_eq!(paint(line).into_iter().map(|(_, text)| text).collect::<String>(), line, "nothing is lost");
        }
    }

    #[test]
    fn says_which_line_is_wrong() {
        assert_eq!(read("keys vim\n\" a comment\nmap x fly\n").unwrap_err(), "line 3: unknown action `fly`");
        assert!(read("approve\n").unwrap_err().starts_with("line 1"));
        assert!(read("section Lonely\n").is_err());
        assert!(read("tree maybe\n").is_err());
        assert!(read("font-size huge\n").is_err() && read("font-size 99\n").is_err());
    }

    #[test]
    fn keeps_a_command_in_place_of_the_one_it_replaces() {
        let text = "\" mine\nsection \"My PRs\" is:pr\n  \\ author:@me\n\n\" keys\nkeys vim\nmap x done\n";
        assert_eq!(keep(text, "keys standard"), "\" mine\nsection \"My PRs\" is:pr\n  \\ author:@me\n\n\" keys\nkeys standard\nmap x done\n");
        assert_eq!(keep(text, "section \"My PRs\" is:open"), "\" mine\nsection \"My PRs\" is:open\n\n\" keys\nkeys vim\nmap x done\n");
        assert_eq!(keep(text, "unmap x"), "\" mine\nsection \"My PRs\" is:pr\n  \\ author:@me\n\n\" keys\nkeys vim\nunmap x\n", "an unmap replaces the map");
        assert!(keep(text, "nmap x undo").ends_with("map x done\nnmap x undo\n"), "another mode's binding is its own");
        assert!(keep(text, "tree off").ends_with("map x done\ntree off\n"));
    }

    #[test]
    fn old_settings_become_a_config() {
        let text = migrated(Some("\" old\nsection Team review\n  is:pr\n  team-review-requested:o/t\nsection Inbox\n  notifications\n"), Some("\" keys\nmap ga approve\n"), true, false, true);
        let rc = read(&text).unwrap();
        let team = Section { title: "Team review".into(), source: Source::Search("is:pr team-review-requested:o/t".into()) };
        assert_eq!(rc.sections, [team, Section { title: "Inbox".into(), source: Source::Notifications }]);
        assert_eq!(rc.maps, ["map ga approve"]);
        assert!(rc.standard && !rc.activity && rc.owned_only);
        assert_eq!(migrated(None, None, false, true, false), DEFAULT, "with nothing saved, it's the usual config");
    }
}
