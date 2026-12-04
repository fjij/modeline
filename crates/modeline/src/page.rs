//! The parts of an app that live in the page around the canvas: the header, the command line, the
//! right-click menu and the panel that edits the config. Each owns its
//! elements, is handed what to show, and says what was picked. What that means is the app's business.

use std::cell::RefCell;

use wasm_bindgen::JsCast;
use web_sys::{Document, Element, HtmlElement, HtmlInputElement, HtmlTextAreaElement, KeyboardEvent, MouseEvent};

use crate::draw::{plan_rect, PAD};
use crate::rc::Paint;

/// The element a mouse event landed in that has `attribute`, and what it says.
fn clicked(e: &MouseEvent, attribute: &str) -> Option<String> {
    let on = e.target().and_then(|target| target.dyn_into::<Element>().ok())?;
    on.closest(&format!("[{attribute}]")).ok()??.get_attribute(attribute)
}

/// Puts the page's own elements after the app's in `document`: the header, the command line, the menu and
/// the panel. Call it before looking any of them up. The header shows the page's icon.
pub fn mount(document: &Document) {
    let _ = document.body().unwrap().insert_adjacent_html("beforeend", include_str!("page.html"));
    let icon = document.query_selector("link[rel=icon]").ok().flatten().and_then(|link| link.get_attribute("href"));
    if let (Some(icon), Some(shown)) = (icon, document.get_element_by_id("bar-icon")) {
        let _ = shown.set_attribute("src", &icon);
    }
}

/// What the header shows.
pub struct Shows<'a> {
    /// Where you are, and what there is to say about it.
    pub title: &'a str,
    pub summary: &'a str,
    /// Who you are, and the address of your picture, if there's one.
    pub name: &'a str,
    pub picture: &'a str,
    /// The buttons that can do something now, by name: the others are greyed out.
    pub able: &'a [(&'a str, bool)],
    /// The buttons that have no use on this screen, by name.
    pub hidden: &'a [(&'a str, bool)],
    /// Whether what's on screen is being fetched: the refresh button turns.
    pub busy: bool,
}

/// The header above the canvas, with its buttons for the mouse, and the plan's buttons.
pub struct Header {
    /// The bar, and the plan's buttons. Presses on them are the app's to listen for.
    pub bar: HtmlElement,
    pub plan_buttons: HtmlElement,
    /// What the bar shows now, so only a change is written to the page.
    shown: RefCell<String>,
}

impl Header {
    /// The header in `document`, by its elements' ids.
    pub fn new(document: &Document) -> Header {
        let element = |id: &str| document.get_element_by_id(id).unwrap().unchecked_into();
        Header { bar: element("bar"), plan_buttons: element("plan-buttons"), shown: RefCell::new(String::new()) }
    }

    fn set(&self, selector: &str, attribute: &str, value: &str) {
        if let Ok(Some(el)) = self.bar.query_selector(selector) {
            let _ = el.set_attribute(attribute, value);
        }
    }

    /// Gives each button its tooltip: what it does, and the keys that do the same.
    pub fn label(&self, hints: &[(&str, String)]) {
        for (name, hint) in hints {
            self.set(&format!("[data-do={name}]"), "title", hint);
        }
    }

    /// Fills the header in. Only what changed is written, so the page isn't laid out again every frame.
    pub fn fill(&self, shows: &Shows) {
        let shown = format!("{}\n{}\n{}\n{}\n{:?}\n{:?}\n{}", shows.title, shows.summary, shows.name, shows.picture, shows.able, shows.hidden, shows.busy);
        if *self.shown.borrow() == shown {
            return;
        }
        let text = |id: &str, text: &str| {
            if let Ok(Some(el)) = self.bar.query_selector(id) {
                el.set_text_content(Some(text));
            }
        };
        let hidden = |hide: bool| if hide { "display: none" } else { "" };
        for (name, able) in shows.able {
            if let Ok(Some(button)) = self.bar.query_selector(&format!("[data-do={name}]")) {
                let _ = button.toggle_attribute_with_force("disabled", !able);
            }
        }
        for (name, hide) in shows.hidden {
            self.set(&format!("[data-do={name}]"), "style", hidden(*hide));
        }
        self.set("[data-do=refresh]", "class", if shows.busy { "busy" } else { "" });
        text("#bar-title", shows.title);
        text("#bar-summary", shows.summary);
        text("#bar-login", shows.name);
        self.set("#bar-avatar", "src", shows.picture);
        self.set("#bar-avatar", "style", hidden(shows.picture.is_empty()));
        *self.shown.borrow_mut() = shown;
    }

    /// The name of the button a press on the header or the plan's buttons landed on. The keyboard stays on
    /// the canvas.
    pub fn pressed(e: &MouseEvent) -> Option<String> {
        e.prevent_default();
        clicked(e, "data-do")
    }

    /// Puts the plan's buttons at the bottom right of its box, on a canvas of `size` under a header
    /// `header_h` tall: to write it, or once it has `started`, to close it. With no plan to answer for, of
    /// `calls` calls, they're hidden.
    pub fn place_plan_buttons(&self, plan: Option<(usize, bool)>, size: (f64, f64), header_h: f64) {
        let buttons = self.plan_buttons.style();
        let Some((calls, started)) = plan else {
            let _ = buttons.set_property("display", "none");
            return;
        };
        let (x, y, w, h) = plan_rect(size, calls);
        let _ = buttons.set_property("display", "flex");
        let _ = buttons.set_property("right", &format!("{}px", size.0 - x - w + PAD));
        let _ = buttons.set_property("top", &format!("{}px", header_h + y + h - 28.0 - PAD));
        if let Ok(Some(write)) = self.plan_buttons.query_selector("[data-do=write]") {
            let _ = write.set_attribute("style", if started { "display: none" } else { "" });
        }
        if let Ok(Some(cancel)) = self.plan_buttons.query_selector("[data-do=cancel]") {
            cancel.set_inner_html(if started { "Close <kbd>n</kbd>" } else { "Cancel <kbd>n</kbd>" });
        }
    }
}

/// A line of a menu.
pub struct Item<P> {
    /// What its choices are choices of, when it's one of several for a setting: they sit together under it.
    pub heading: &'static str,
    pub label: String,
    /// The keys that do the same.
    pub hint: String,
    /// What picking it means, to the app.
    pub pick: P,
}

/// The right-click menu: its element, and what each of its lines means.
pub struct Menu<P> {
    element: HtmlElement,
    picks: Vec<P>,
}

impl<P: Clone> Menu<P> {
    pub fn new(element: HtmlElement) -> Self {
        Menu { element, picks: Vec::new() }
    }

    /// Shows `items` with the menu's corner at (`left`, `top`), or as near as keeps it within `room`: how far
    /// right its left edge can go, and how far down its bottom.
    pub fn open(&mut self, items: Vec<Item<P>>, (left, top): (f64, f64), room: (f64, f64)) {
        let document = web_sys::window().unwrap().document().unwrap();
        self.element.set_inner_html("");
        for (i, item) in items.iter().enumerate() {
            if !item.heading.is_empty() && i.checked_sub(1).map(|before| items[before].heading) != Some(item.heading) {
                let heading = document.create_element("p").unwrap();
                heading.set_text_content(Some(item.heading));
                let _ = self.element.append_child(&heading);
            }
            let line = document.create_element("div").unwrap();
            line.set_text_content(Some(&item.label));
            let _ = line.set_attribute("data-i", &i.to_string());
            let keys = document.create_element("span").unwrap();
            keys.set_text_content(Some(&item.hint));
            let _ = line.append_child(&keys);
            let _ = self.element.append_child(&line);
        }
        self.picks = items.into_iter().map(|item| item.pick).collect();
        // Kept on screen: each line is about 26px tall.
        let (left, top) = (left.min(room.0).max(0.0), top.min(room.1 - 26.0 * self.picks.len() as f64 - 12.0).max(0.0));
        let style = self.element.style();
        let _ = style.set_property("left", &format!("{left}px"));
        let _ = style.set_property("top", &format!("{top}px"));
        let _ = style.set_property("display", "block");
    }

    pub fn close(&self) {
        let _ = self.element.style().set_property("display", "none");
    }

    /// Closes the menu, and says what the line a click landed on means. The keyboard stays where it is.
    pub fn pick(&self, e: &MouseEvent) -> Option<P> {
        e.prevent_default();
        self.close();
        self.picks.get(clicked(e, "data-i")?.parse::<usize>().ok()?).cloned()
    }
}

/// The panel in the middle of the screen that edits text: the config, with its lines numbered and coloured.
pub struct Panel {
    panel: HtmlElement,
    /// Where the text is typed. Its events are the app's to listen for.
    pub text: HtmlTextAreaElement,
    /// The text in colour, behind where it's typed, and its line numbers.
    paint: HtmlElement,
    nums: HtmlElement,
    error: Element,
    title: Element,
}

/// What a key or a button of the panel asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    Save,
    Close,
}

/// How a line of the panel's text is coloured: in parts, each with what it is.
pub type Colour<'a> = &'a dyn Fn(&str) -> Vec<(Paint, &str)>;

/// Colours nothing: for text that isn't a config.
pub fn plain(line: &str) -> Vec<(Paint, &str)> {
    vec![(Paint::Plain, line)]
}

impl Panel {
    /// The panel in `document`, by its elements' ids.
    pub fn new(document: &Document) -> Panel {
        let element = |id: &str| document.get_element_by_id(id).unwrap();
        Panel {
            panel: element("keymap").unchecked_into(),
            text: element("keymap-text").unchecked_into(),
            paint: element("keymap-paint").unchecked_into(),
            nums: element("keymap-nums").unchecked_into(),
            error: element("keymap-error"),
            title: element("keymap-hint"),
        }
    }

    /// Opens the panel on `text`, under `title`, and gives it the keyboard.
    pub fn open(&self, title: &str, text: &str, colour: Colour) {
        self.title.set_text_content(Some(title));
        self.text.set_value(text);
        self.error.set_text_content(None);
        self.paint(colour);
        let _ = self.panel.style().set_property("display", "flex");
        let _ = self.text.focus();
    }

    pub fn close(&self) {
        let _ = self.panel.style().set_property("display", "none");
    }

    pub fn value(&self) -> String {
        self.text.value()
    }

    /// Says what's wrong with the text. An error that starts "line 3:" marks that line's number.
    pub fn fail(&self, error: &str, colour: Colour) {
        self.error.set_text_content(Some(error));
        self.paint(colour);
    }

    /// Colours the text behind where it's typed, and numbers its lines. The line an error is on has its
    /// number marked.
    pub fn paint(&self, colour: Colour) {
        let escape = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let painted = |line: &str| -> String {
            let parts = colour(line).into_iter().map(|(paint, text)| match paint {
                Paint::Comment => format!("<span class=comment>{}</span>", escape(text)),
                Paint::Command => format!("<span class=command>{}</span>", escape(text)),
                Paint::Keys => format!("<span class=keys>{}</span>", escape(text)),
                Paint::Title => format!("<span class=title>{}</span>", escape(text)),
                Paint::Plain => escape(text),
            });
            parts.collect()
        };
        let text = self.text.value();
        let lines: Vec<String> = text.split('\n').map(painted).collect();
        let error = self.error.text_content().unwrap_or_default();
        let wrong = error.strip_prefix("line ").and_then(|rest| rest.split(':').next()?.parse::<usize>().ok());
        let nums: Vec<String> = (1..=lines.len()).map(|n| if Some(n) == wrong { format!("<b>{n}</b>") } else { n.to_string() }).collect();
        // A last line with nothing on it still takes room.
        self.paint.set_inner_html(&format!("{}\n", lines.join("\n")));
        self.nums.set_inner_html(&format!("{}\n", nums.join("\n")));
        self.scroll();
    }

    /// Keeps the colours and line numbers where the text has scrolled to.
    pub fn scroll(&self) {
        self.paint.set_scroll_top(self.text.scroll_top());
        self.paint.set_scroll_left(self.text.scroll_left());
        self.nums.set_scroll_top(self.text.scroll_top());
    }

    /// What a key typed in the panel asks for: Esc closes, and Ctrl+Enter saves. The key goes no further.
    pub fn key(e: &KeyboardEvent) -> Option<Ask> {
        e.stop_propagation();
        match e.key().as_str() {
            "Escape" => Some(Ask::Close),
            "Enter" if e.ctrl_key() || e.meta_key() => {
                e.prevent_default();
                Some(Ask::Save)
            }
            _ => None,
        }
    }

    /// What a click on the panel's Save and Cancel buttons asks for.
    pub fn button(e: &MouseEvent) -> Option<Ask> {
        let name = e.target().and_then(|target| target.dyn_into::<Element>().ok())?.get_attribute("data-do")?;
        match name.as_str() {
            "save" => Some(Ask::Save),
            "cancel" => Some(Ask::Close),
            _ => None,
        }
    }
}

/// What the command line is taking: a command, text to narrow the list of keys with, or a search.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Asking {
    Command,
    Keys,
    Search,
}

/// What the command being typed takes, to show over the matches: its `args`, with the one being typed, `at`,
/// marked.
pub struct Usage {
    pub name: &'static str,
    pub args: &'static str,
    pub about: &'static str,
    pub at: usize,
}

/// What a match shows besides its name and what it is: the keys that run it, and a picture's address.
/// Either can be empty.
pub struct Extra {
    pub keys: String,
    pub picture: String,
}

/// What Tab would fill in, to show after what's typed: the rest of the best match's name when `word`, what's
/// being typed, is how it starts. When it isn't, and `arrow` allows, the whole name after an arrow.
pub fn ghost(word: &str, best: Option<&str>, arrow: bool) -> String {
    match best {
        Some(name) if name.to_lowercase().starts_with(&word.to_lowercase()) => name.get(word.len()..).unwrap_or_default().to_string(),
        Some(name) if arrow => format!("  → {name}"),
        _ => String::new(),
    }
}

/// vim's command line, at the bottom left, with the list of what matches what's typed above it. It owns its
/// elements and what Tab is cycling through. What matches, and what a line means, is the app's business.
pub struct CommandLine {
    line: HtmlElement,
    /// Where it's typed. Its events are the app's to listen for.
    pub input: HtmlInputElement,
    /// What Tab would fill in, shown after what's typed.
    ghost: HtmlElement,
    /// ":" for commands, "?" for keys, "/" while searching.
    prompt: HtmlElement,
    /// The matches, above the line. Clicks on it are the app's to listen for.
    pub list: HtmlElement,
    pub asking: Asking,
    /// What Tab cycles through: the matches for what was typed, each a name and what it is, and which one is
    /// filled in.
    pub completing: Option<(Vec<(String, String)>, usize)>,
}

impl CommandLine {
    /// The command line in `document`, by its elements' ids.
    pub fn new(document: &Document) -> CommandLine {
        let element = |id: &str| document.get_element_by_id(id).unwrap();
        CommandLine {
            line: element("cmdline").unchecked_into(),
            input: element("cmd").unchecked_into(),
            ghost: element("cmd-ghost").unchecked_into(),
            prompt: element("cmd-prompt").unchecked_into(),
            list: element("cmd-list").unchecked_into(),
            asking: Asking::Command,
            completing: None,
        }
    }

    pub fn value(&self) -> String {
        self.input.value()
    }

    pub fn set_value(&self, value: &str) {
        self.input.set_value(value);
    }

    /// Whether it's taking a search, and whether it's listing keys.
    pub fn searching(&self) -> bool {
        self.asking == Asking::Search
    }

    pub fn helping(&self) -> bool {
        self.asking == Asking::Keys
    }

    /// Opens it for `asking`, holding `value`, with the caret after it. The app then shows what matches.
    pub fn open(&mut self, asking: Asking, value: &str) {
        self.asking = asking;
        self.prompt.set_text_content(Some(match asking {
            Asking::Command => ":",
            Asking::Keys => "?",
            Asking::Search => "/",
        }));
        self.input.set_value(value);
        self.completing = None;
        self.ghost.set_inner_html("");
        let _ = self.line.style().set_property("display", "flex");
        let _ = self.input.focus();
        let end = value.encode_utf16().count() as u32;
        let _ = self.input.set_selection_range(end, end);
    }

    pub fn close(&mut self) {
        self.asking = Asking::Command;
        self.prompt.set_text_content(Some(":"));
        let _ = self.line.style().set_property("display", "none");
        let _ = self.list.style().set_property("display", "none");
        let _ = self.input.blur();
    }

    /// Moves Tab on to the next (`step` 1) or previous (-1) match, and returns its name. `fresh` are the
    /// matches for what's typed, to start cycling through when nothing is being cycled yet.
    pub fn step(&mut self, step: isize, fresh: impl FnOnce() -> Vec<(String, String)>) -> Option<String> {
        let (matches, at) = match self.completing.take() {
            Some((matches, at)) => {
                let n = (matches.len() as isize).max(1);
                (matches, (at as isize + step).rem_euclid(n) as usize)
            }
            None => {
                let matches = fresh();
                let at = if step > 0 { 0 } else { matches.len().saturating_sub(1) };
                (matches, at)
            }
        };
        let name = matches.get(at)?.0.clone();
        self.completing = Some((matches, at));
        Some(name)
    }

    /// Lists `matches` above the line, marking the one Tab filled in, under the `usage` of the command being
    /// typed. `extra` says what each match shows besides. The best match is the first, and `ghost` is what
    /// shows of it after what's typed.
    pub fn show(&self, matches: &[(String, String)], usage: Option<Usage>, ghost: &str, extra: impl Fn(&str) -> Extra) {
        let chosen = self.completing.as_ref().and_then(|(matches, at)| Some(matches.get(*at)?.0.as_str()));
        let document = web_sys::window().unwrap().document().unwrap();
        let element = |tag: &str, text: &str| {
            let el = document.create_element(tag).unwrap();
            el.set_text_content(Some(text));
            el
        };
        self.list.set_inner_html("");
        let shown = usage.is_some() || !matches.is_empty();
        // Once a command is named, what it does and takes stays up, with the part being typed marked.
        if let Some(usage) = usage {
            let line = element("div", "");
            line.set_class_name("usage");
            let _ = line.append_child(&element("b", usage.name));
            for (k, arg) in usage.args.split(' ').filter(|arg| !arg.is_empty()).enumerate() {
                let _ = line.append_child(&element(if k == usage.at { "u" } else { "i" }, arg));
                let _ = line.append_with_str_1(" ");
            }
            let _ = line.append_with_str_1(usage.about);
            let _ = self.list.append_child(&line);
        }
        for (name, about) in matches {
            let item = element("div", "");
            if Some(name.as_str()) == chosen {
                item.set_class_name("on");
            }
            let Extra { keys, picture } = extra(name);
            if !picture.is_empty() {
                let img = element("img", "");
                let _ = img.set_attribute("src", &picture);
                let _ = item.append_child(&img);
            }
            // The keys that run a command show at the right.
            if !keys.is_empty() {
                let _ = item.append_child(&element("span", &keys));
            }
            let _ = item.append_child(&element("b", name));
            let _ = item.append_with_str_1(about);
            let _ = item.set_attribute("data-name", name);
            let _ = self.list.append_child(&item);
            if Some(name.as_str()) == chosen {
                item.scroll_into_view_with_bool(false);
            }
        }
        let _ = self.list.style().set_property("display", if shown { "flex" } else { "none" });
        self.ghost.set_inner_html("");
        let _ = self.ghost.append_child(&element("span", &self.value()));
        let _ = self.ghost.append_child(&element("span", ghost));
    }

    /// The name of the match a click in the list landed on. The keyboard stays in the command line.
    pub fn clicked(e: &MouseEvent) -> Option<String> {
        e.prevent_default();
        clicked(e, "data-name")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ghost_is_the_rest_of_the_best_match_or_points_at_it() {
        assert_eq!(ghost("fo", Some("fold"), true), "ld");
        assert_eq!(ghost("FO", Some("fold"), false), "ld", "whatever its case");
        assert_eq!(ghost("ol", Some("fold"), true), "  → fold");
        assert_eq!(ghost("ol", Some("fold"), false), "");
        assert_eq!(ghost("fo", None, true), "");
    }
}
