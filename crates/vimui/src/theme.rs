//! Colour themes: one value that gives the canvas its colours and the page's elements theirs, so the two
//! never disagree. A theme is picked by name, and any of its colours can be set to another. Pure.

/// The colours everything is drawn in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// Whether it's light on dark: the browser's own parts, like scrollbars, follow.
    pub dark: bool,
    pub bg: &'static str,
    pub surface: &'static str,
    pub text: &'static str,
    pub muted: &'static str,
    pub accent: &'static str,
    pub selection: &'static str,
    /// Fill behind the row the cursor is on: a shade past `selection`, to tell it from other selected rows.
    pub cursor: &'static str,
    /// Fill behind search matches.
    pub search: &'static str,
    pub border: &'static str,
    pub add: &'static str,
    pub del: &'static str,
    pub hunk: &'static str,
    pub good: &'static str,
    pub bad: &'static str,
    pub wait: &'static str,
    /// What's merged: purple, where there is one.
    pub merged: &'static str,
    /// Text on a pill or a button filled with `good`, `bad`, `muted`, `accent` or `merged`.
    pub on_fill: &'static str,
    /// Syntax colours: keywords, strings, comments, numbers, types and function calls.
    pub syntax: [&'static str; 6],
}

pub const LIGHT: Theme = Theme {
    dark: false,
    bg: "#ffffff",
    surface: "#f4f4f5",
    text: "#18181b",
    muted: "#71717a",
    accent: "#3b82f6",
    selection: "#dbeafe",
    cursor: "#bfdbfe",
    search: "#fde68a",
    border: "#e4e4e7",
    add: "#e6ffec",
    del: "#ffebe9",
    hunk: "#f1f5f9",
    good: "#16a34a",
    bad: "#dc2626",
    wait: "#d97706",
    merged: "#8250df",
    on_fill: "#ffffff",
    syntax: ["#cf222e", "#0a3069", "#6e7781", "#0550ae", "#953800", "#8250df"],
};

pub const DARK: Theme = Theme {
    dark: true,
    bg: "#0f0f11",
    surface: "#1b1b1f",
    text: "#e4e4e7",
    muted: "#a1a1aa",
    accent: "#60a5fa",
    selection: "#1e3a5f",
    cursor: "#27507f",
    search: "#854d0e",
    border: "#27272a",
    add: "#0f2a1a",
    del: "#2d1416",
    hunk: "#171c26",
    good: "#4ade80",
    bad: "#f87171",
    wait: "#fbbf24",
    merged: "#a78bfa",
    on_fill: "#0f0f11",
    syntax: ["#ff7b72", "#a5d6ff", "#8b949e", "#79c0ff", "#ffa657", "#d2a8ff"],
};

/// A well-known palette, by the colours it publishes. The rest of a theme is worked out from these: fills
/// are the background tinted with one of them, so they suit any palette. An empty `muted` or comment colour
/// is worked out too, where the palette's own is too faint to read.
struct Palette {
    name: &'static str,
    dark: bool,
    bg: &'static str,
    surface: &'static str,
    text: &'static str,
    muted: &'static str,
    accent: &'static str,
    good: &'static str,
    bad: &'static str,
    wait: &'static str,
    merged: &'static str,
    syntax: [&'static str; 6],
}

const PALETTES: &[Palette] = &[
    // Solarized, by Ethan Schoonover. Text is base02 on the light one and base1 on the dark, a step
    // stronger than its body text, to read on a selected row.
    Palette {
        name: "solarized-light",
        dark: false,
        bg: "#fdf6e3",
        surface: "#eee8d5",
        text: "#073642",
        muted: "#657b83",
        accent: "#268bd2",
        good: "#859900",
        bad: "#dc322f",
        wait: "#cb4b16",
        merged: "#6c71c4",
        syntax: ["#859900", "#2aa198", "#93a1a1", "#d33682", "#b58900", "#268bd2"],
    },
    Palette {
        name: "solarized-dark",
        dark: true,
        bg: "#002b36",
        surface: "#073642",
        text: "#93a1a1",
        muted: "#657b83",
        accent: "#268bd2",
        good: "#859900",
        bad: "#dc322f",
        wait: "#b58900",
        merged: "#6c71c4",
        syntax: ["#859900", "#2aa198", "#657b83", "#d33682", "#b58900", "#268bd2"],
    },
    // Gruvbox dark, by Pavel Pertsev.
    Palette {
        name: "gruvbox-dark",
        dark: true,
        bg: "#282828",
        surface: "#3c3836",
        text: "#ebdbb2",
        muted: "#a89984",
        accent: "#83a598",
        good: "#b8bb26",
        bad: "#fb4934",
        wait: "#fabd2f",
        merged: "#d3869b",
        syntax: ["#fb4934", "#b8bb26", "#928374", "#d3869b", "#fabd2f", "#8ec07c"],
    },
    // Nord, by Arctic Ice Studio. Its comment colour, nord3, is too faint for text here.
    Palette {
        name: "nord",
        dark: true,
        bg: "#2e3440",
        surface: "#3b4252",
        text: "#d8dee9",
        muted: "",
        accent: "#88c0d0",
        good: "#a3be8c",
        bad: "#bf616a",
        wait: "#ebcb8b",
        merged: "#b48ead",
        syntax: ["#81a1c1", "#a3be8c", "", "#b48ead", "#8fbcbb", "#88c0d0"],
    },
    // Catppuccin Mocha.
    Palette {
        name: "catppuccin-mocha",
        dark: true,
        bg: "#1e1e2e",
        surface: "#313244",
        text: "#cdd6f4",
        muted: "#a6adc8",
        accent: "#89b4fa",
        good: "#a6e3a1",
        bad: "#f38ba8",
        wait: "#fab387",
        merged: "#cba6f7",
        syntax: ["#cba6f7", "#a6e3a1", "#9399b2", "#fab387", "#f9e2af", "#89b4fa"],
    },
    // Tokyo Night, by Folke Lemaitre after enkia. Its comment colour is too faint for text here.
    Palette {
        name: "tokyo-night",
        dark: true,
        bg: "#1a1b26",
        surface: "#292e42",
        text: "#c0caf5",
        muted: "#737aa2",
        accent: "#7aa2f7",
        good: "#9ece6a",
        bad: "#f7768e",
        wait: "#e0af68",
        merged: "#bb9af7",
        syntax: ["#bb9af7", "#9ece6a", "", "#ff9e64", "#2ac3de", "#7aa2f7"],
    },
];

/// The themes there are, by name. `system` is light or dark, as the system is.
pub fn names() -> Vec<&'static str> {
    ["system", "light", "dark"].into_iter().chain(PALETTES.iter().map(|palette| palette.name)).collect()
}

/// The colours of a theme that can each be set to another, by name.
pub const COLORS: &[&str] = &[
    "bg", "surface", "text", "muted", "accent", "selection", "cursor", "search", "border", "add", "del", "hunk", "good", "bad", "wait", "merged", "on-fill", "keyword", "string", "comment",
    "number", "type", "function",
];

/// A colour written as #rgb or #rrggbb, as its red, green and blue from 0 to 255.
fn rgb(hex: &str) -> Option<[f64; 3]> {
    let digits = hex.strip_prefix('#')?;
    let digit = |at: usize| digits.get(at..=at).and_then(|d| u8::from_str_radix(d, 16).ok()).map(f64::from);
    match digits.len() {
        3 => Some([digit(0)? * 17.0, digit(1)? * 17.0, digit(2)? * 17.0]),
        6 => Some([digit(0)? * 16.0 + digit(1)?, digit(2)? * 16.0 + digit(3)?, digit(4)? * 16.0 + digit(5)?]),
        _ => None,
    }
}

/// The colour `part` of the way from `a` to `b`. A colour that doesn't read is black.
pub fn mix(a: &str, b: &str, part: f64) -> String {
    let (a, b) = (rgb(a).unwrap_or_default(), rgb(b).unwrap_or_default());
    let between = |k: usize| (a[k] + (b[k] - a[k]) * part).round() as u8;
    format!("#{:02x}{:02x}{:02x}", between(0), between(1), between(2))
}

/// How well `a` reads on `b`, as WCAG counts it: from 1, the same colour, to 21, black on white.
pub fn contrast(a: &str, b: &str) -> f64 {
    let light = |hex: &str| {
        let channel = |c: f64| if c / 255.0 <= 0.04045 { c / 255.0 / 12.92 } else { ((c / 255.0 + 0.055) / 1.055).powf(2.4) };
        let [r, g, b] = rgb(hex).unwrap_or_default();
        0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Keeps a colour that was worked out for as long as the page lives. Themes change rarely, and are small.
fn kept(color: String) -> &'static str {
    Box::leak(color.into_boxed_str())
}

/// `color`, or if it reads worse than `least` on any of `fills`, as little nearer to `text` as makes it read.
fn readable(color: &str, text: &str, fills: &[&str], least: f64) -> String {
    let reads = |color: &str| fills.iter().all(|fill| contrast(color, fill) >= least);
    (0..=10).map(|step| mix(color, text, step as f64 / 10.0)).find(|color| reads(color)).unwrap_or(text.to_string())
}

/// The theme a palette comes to. A palette's colours are used as they are where they read; one that doesn't
/// read on what it's drawn on is moved toward the text's colour until it does, and a fill that text doesn't
/// read on is tinted less.
fn of(p: &Palette) -> Theme {
    // The background tinted with a colour, as strongly as `part` or as still lets text read on it.
    let tint = |with: &str, part: f64| {
        let parts = (0..12).map(|step| part * 0.88_f64.powi(step));
        kept(parts.map(|part| mix(p.bg, with, part)).find(|fill| contrast(p.text, fill) >= 4.5).unwrap_or(p.bg.to_string()))
    };
    let (selection, cursor, search) = (tint(p.accent, 0.2), tint(p.accent, 0.32), tint(p.wait, 0.3));
    let (add, del) = (tint(p.good, 0.14), tint(p.bad, 0.14));
    let muted = if p.muted.is_empty() { mix(p.bg, p.text, 0.6) } else { p.muted.to_string() };
    let muted = kept(readable(&muted, p.text, &[p.bg, p.surface, cursor], 3.0));
    // Marks show on the page and on the cursor's row.
    let mark = |color: &str| kept(readable(&readable(color, p.text, &[p.bg], 3.0), p.text, &[cursor], 2.0));
    let (accent, good, bad, wait, merged) = (mark(p.accent), mark(p.good), mark(p.bad), mark(p.wait), mark(p.merged));
    // Text on a fill is the background's colour or the text's, whichever reads better on the worst of them.
    let fills = [good, bad, muted, accent, merged];
    let reads = |on: &&str| fills.iter().map(|fill| contrast(on, fill)).fold(f64::INFINITY, f64::min);
    let on_fill = [p.bg, p.text].into_iter().max_by(|a, b| reads(a).total_cmp(&reads(b))).unwrap_or(p.bg);
    let code = |color: &str| kept(readable(if color.is_empty() { muted } else { color }, p.text, &[p.bg, add, del], 3.0));
    Theme {
        dark: p.dark,
        bg: p.bg,
        surface: p.surface,
        text: p.text,
        muted,
        accent,
        selection,
        cursor,
        search,
        border: kept(mix(p.bg, p.text, 0.18)),
        add,
        del,
        hunk: kept(mix(p.bg, p.accent, 0.08)),
        good,
        bad,
        wait,
        merged,
        on_fill,
        syntax: p.syntax.map(code),
    }
}

/// The theme called `name`, if there's one. `system_dark` says which `system` is.
pub fn named(name: &str, system_dark: bool) -> Option<Theme> {
    match name {
        "system" => Some(if system_dark { DARK } else { LIGHT }),
        "light" => Some(LIGHT),
        "dark" => Some(DARK),
        _ => PALETTES.iter().find(|palette| palette.name == name).map(of),
    }
}

/// What's wrong with setting the colour called `name` to `hex`, if anything.
pub fn check_color(name: &str, hex: &str) -> Result<(), String> {
    if !COLORS.contains(&name) {
        return Err(format!("`{name}` isn't a colour. They are: {}", COLORS.join(", ")));
    }
    rgb(hex).map(drop).ok_or(format!("`{hex}` isn't a colour: write it as #rrggbb"))
}

/// `theme` with each of `colors`, a name and a colour, set on top of it. Ones that don't read are left out.
pub fn with(mut theme: Theme, colors: &[(String, String)]) -> Theme {
    for (name, hex) in colors.iter().filter(|(name, hex)| check_color(name, hex).is_ok()) {
        let hex = kept(hex.clone());
        match name.as_str() {
            "bg" => theme.bg = hex,
            "surface" => theme.surface = hex,
            "text" => theme.text = hex,
            "muted" => theme.muted = hex,
            "accent" => theme.accent = hex,
            "selection" => theme.selection = hex,
            "cursor" => theme.cursor = hex,
            "search" => theme.search = hex,
            "border" => theme.border = hex,
            "add" => theme.add = hex,
            "del" => theme.del = hex,
            "hunk" => theme.hunk = hex,
            "good" => theme.good = hex,
            "bad" => theme.bad = hex,
            "wait" => theme.wait = hex,
            "merged" => theme.merged = hex,
            "on-fill" => theme.on_fill = hex,
            syntax => theme.syntax[COLORS.iter().position(|color| *color == syntax).unwrap_or(0) - (COLORS.len() - 6)] = hex,
        }
    }
    theme
}

/// The page's CSS variables for a theme, each with its value: what its elements outside the canvas take
/// their colours from.
pub fn css(t: &Theme) -> Vec<(&'static str, &'static str)> {
    vec![
        ("color-scheme", if t.dark { "dark" } else { "light" }),
        ("--bg", t.bg),
        ("--card", t.surface),
        ("--text", t.text),
        ("--muted", t.muted),
        ("--border", t.border),
        ("--selection", t.selection),
        ("--line", t.selection),
        ("--comment", t.muted),
        ("--command", t.accent),
        ("--keys", t.merged),
        ("--title", t.good),
        ("--good", t.good),
        ("--bad", t.bad),
        ("--on-fill", t.on_fill),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_mix_and_contrast() {
        assert_eq!((mix("#000000", "#ffffff", 0.5), mix("#fff", "#102030", 1.0), mix("#102030", "#fff", 0.0)), ("#808080".into(), "#102030".into(), "#102030".into()));
        assert_eq!((contrast("#000000", "#ffffff").round(), contrast("#777", "#777")), (21.0, 1.0));
    }

    #[test]
    fn a_theme_is_picked_by_name_and_its_colours_set_on_top() {
        assert_eq!(names(), ["system", "light", "dark", "solarized-light", "solarized-dark", "gruvbox-dark", "nord", "catppuccin-mocha", "tokyo-night"]);
        assert_eq!((named("system", true), named("system", false), named("nope", true)), (Some(DARK), Some(LIGHT), None));
        assert_eq!(named("nord", false).map(|theme| (theme.bg, theme.dark)), Some(("#2e3440", true)));
        let colors = [("accent".to_string(), "#ff8800".to_string()), ("function".to_string(), "#123456".to_string()), ("nope".to_string(), "#000000".to_string())];
        let theme = with(LIGHT, &colors);
        assert_eq!((theme.accent, theme.syntax[5], theme.bg), ("#ff8800", "#123456", LIGHT.bg));
        assert!(check_color("accent", "#f80").is_ok());
        assert!(check_color("accent", "orange").unwrap_err().contains("#rrggbb"));
        assert!(check_color("ink", "#000000").unwrap_err().contains("isn't a colour"));
        assert!(css(&DARK).contains(&("--bg", DARK.bg)) && css(&DARK).contains(&("color-scheme", "dark")));
    }

    #[test]
    fn every_theme_reads() {
        let faint = std::cell::RefCell::new(Vec::new());
        for name in names() {
            let t = named(name, false).unwrap();
            let reads = |what: &str, a: &str, b: &str, least: f64| {
                if contrast(a, b) < least {
                    faint.borrow_mut().push(format!("{name}: {what} is {:.1}, under {least}", contrast(a, b)));
                }
            };
            for (on, fill) in [("the page", t.bg), ("a surface", t.surface), ("the cursor's row", t.cursor), ("a selected row", t.selection), ("a search match", t.search), ("an added line", t.add), ("a removed line", t.del)] {
                reads(&format!("text on {on}"), t.text, fill, 4.5);
            }
            for (on, fill) in [("the page", t.bg), ("a surface", t.surface), ("the cursor's row", t.cursor)] {
                reads(&format!("muted text on {on}"), t.muted, fill, 3.0);
            }
            for mark in [t.accent, t.good, t.bad, t.wait, t.merged] {
                reads("a mark on the page", mark, t.bg, 3.0);
                reads("a mark on the cursor's row", mark, t.cursor, 2.0);
            }
            for fill in [t.good, t.bad, t.muted, t.accent, t.merged] {
                reads("text on a pill", t.on_fill, fill, 3.0);
            }
            for code in t.syntax {
                for (on, fill) in [("the page", t.bg), ("an added line", t.add), ("a removed line", t.del)] {
                    reads(&format!("code on {on}"), code, fill, 3.0);
                }
            }
        }
        assert_eq!(faint.into_inner(), Vec::<String>::new());
    }
}
