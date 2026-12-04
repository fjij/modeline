//! The parts of the shell that live in the page, not on the canvas: the command line, the panel that edits
//! the config, the right-click menu and the header.

use super::*;

impl App {
    pub(super) fn open_cmd(&mut self, value: &str) {
        self.cmd.open(Asking::Command, value);
        self.show_matches();
    }

    /// Opens the command line to list the keys that do something. Typing narrows them down.
    pub(super) fn open_help(&mut self) {
        self.cmd.open(Asking::Keys, "");
        self.show_matches();
    }

    pub(super) fn close_cmd(&mut self) {
        self.cmd.close();
    }

    /// The command being given something on `line`, and that something so far: for `theme nor`, the theme
    /// command and "nor". None while the command itself is being typed.
    fn valued(line: &str) -> Option<(&'static commands::Command, &str)> {
        let (command, rest) = commands::split(line)?;
        Some((command, rest?)).filter(|(command, _)| matches!(command.takes, Takes::Asks | Takes::Text))
    }

    /// Fills in the next (`step` 1) or previous (-1) match for what was typed, like vim's wildmenu.
    fn complete(&mut self, step: isize) {
        let fresh = self.cmd.completing.is_none().then(|| self.candidates());
        let Some(name) = self.cmd.step(step, || fresh.unwrap_or_default()) else { return };
        self.cmd.set_value(&Self::filled(&self.cmd.value(), &name));
        self.show_matches();
    }

    /// `line` with the match `name` filled in: a command fills the line, and something a command takes fills
    /// what's typed after it.
    fn filled(line: &str, name: &str) -> String {
        match Self::valued(line) {
            Some((_, value)) => format!("{}{name}", &line[..line.len() - value.len()]),
            None => name.to_string(),
        }
    }

    /// What can fill in what's typed: commands, or what the command being typed takes, like a theme's name.
    /// Each comes with a note on what it is.
    fn candidates(&self) -> Vec<(String, String)> {
        let line = self.cmd.value();
        if self.cmd.helping() {
            let typed = line.to_lowercase();
            let fits = |c: &&commands::Command| !self.key_of(c.action).is_empty();
            let has = |c: &&commands::Command| [c.name, c.about, &self.key_of(c.action)].iter().any(|text| text.to_lowercase().contains(&typed));
            // The best match is listed last, so the first command is.
            return commands::COMMANDS.iter().rev().filter(fits).filter(has).map(|c| (c.name.to_string(), c.about.to_string())).collect();
        }
        let Some((command, value)) = Self::valued(&line) else {
            // With nothing typed, what the menu offers for the cursor comes first.
            let here = if line.is_empty() { self.offers() } else { Vec::new() };
            let mut found: Vec<(String, String)> = here.into_iter().map(|(label, action)| (commands::of(action).name.to_string(), label.to_string())).collect();
            for command in commands::matching(&line) {
                if !found.iter().any(|(name, _)| name == command.name) {
                    found.push((command.name.to_string(), command.about.to_string()));
                }
            }
            return found;
        };
        let options: Vec<&str> = match command.action {
            Action::Keys => vec!["vim", "standard"],
            Action::Theme => modeline::theme::names(),
            // A colour's name, then the colour.
            Action::Color if !value.contains(' ') => modeline::theme::COLORS.to_vec(),
            _ => Vec::new(),
        };
        let word = value.to_lowercase();
        options.into_iter().filter(|name| name.contains(&word)).map(|name| (name.to_string(), String::new())).collect()
    }

    /// Lists what matches what's typed above the command line, marking the one Tab filled in.
    pub(super) fn show_matches(&self) {
        let matches = match &self.cmd.completing {
            Some((matches, _)) => matches.clone(),
            None => self.candidates(),
        };
        let line = self.cmd.value();
        let named = commands::split(&line).and_then(|(command, rest)| Some((command, rest?)));
        let usage = named.map(|(command, rest)| page::Usage { name: command.name, args: command.args, about: command.about, at: commands::arg_at(command.args, rest.trim_start()) });
        // A command shows the keys that run it. What a command takes shows nothing more.
        let valued = Self::valued(&line);
        let keys = |name: &str| commands::named(name).filter(|_| valued.is_none()).map(|c| self.key_of(c.action)).unwrap_or_default();
        // What Tab would fill in: the rest of the best match's name, or the name itself when what's typed
        // isn't how it starts.
        let word = valued.map_or(line.as_str(), |(_, value)| value);
        let best = matches.first().filter(|_| self.cmd.completing.is_none() && !line.is_empty()).map(|(name, _)| name.as_str());
        self.cmd.show(&matches, usage, &page::ghost(word, best, true), |name| page::Extra { keys: keys(name), picture: String::new() });
    }

    /// A click on a listed command runs it. A click on something a command takes fills it in and runs it.
    pub(super) fn pick_match(&mut self, e: &MouseEvent) {
        let Some(name) = page::CommandLine::clicked(e) else { return };
        let line = Self::filled(&self.cmd.value(), &name);
        self.close_cmd();
        self.command(&line);
        self.draw();
    }

    pub(super) fn cmd_key(&mut self, e: &KeyboardEvent) {
        e.stop_propagation();
        if self.cmd.searching() {
            return self.search_key(e);
        }
        match e.key().as_str() {
            "Enter" => {
                e.prevent_default();
                let line = self.cmd.value();
                // What's typed runs if it names a command. If it's only part of a name, the first match runs.
                let named = line.is_empty() || line.contains(' ') || commands::named(&line).is_some();
                let line = self.candidates().into_iter().next().filter(|_| !named).map_or(line, |(name, _)| name);
                self.close_cmd();
                self.command(&line);
            }
            // The best match is at the bottom, so up is the next one.
            "ArrowUp" => {
                e.prevent_default();
                self.complete(1);
            }
            "ArrowDown" => {
                e.prevent_default();
                self.complete(-1);
            }
            "Tab" => {
                e.prevent_default();
                self.complete(if e.shift_key() { -1 } else { 1 });
            }
            "Escape" => self.close_cmd(),
            "Backspace" if self.cmd.value().is_empty() => self.close_cmd(),
            _ => return,
        }
        self.draw();
    }

    fn search_key(&mut self, e: &KeyboardEvent) {
        match e.key().as_str() {
            "Enter" => {
                e.prevent_default();
                let query = self.cmd.value();
                self.close_cmd();
                if !query.is_empty() {
                    self.search = Some(query);
                    self.find(true, 1);
                }
            }
            // Like vim, Esc cancels a search.
            "Escape" => self.close_cmd(),
            "Backspace" if self.cmd.value().is_empty() => self.close_cmd(),
            _ => return,
        }
        self.draw();
    }

    /// Does what a key or button of the config's panel asks for. A config is kept if it reads: an empty one
    /// is the usual one.
    pub(super) fn ask_panel(&mut self, ask: Option<page::Ask>) {
        match ask {
            Some(page::Ask::Save) => {
                let text = Some(self.panel.value()).filter(|text| !text.trim().is_empty()).unwrap_or(rc::DEFAULT.to_string());
                match self.set_config(text) {
                    Ok(()) => self.panel.close(),
                    Err(err) => self.panel.fail(&err, &rc::paint),
                }
            }
            Some(page::Ask::Close) => self.panel.close(),
            None => return,
        }
        self.draw();
    }

    /// What the menu offers for the cursor: what can be done there, each with its label.
    fn offers(&self) -> Vec<(&'static str, Action)> {
        let target = match self.selected {
            None => menu::Target::Board,
            Some(item) => match (item, nav::is_add(&self.board, item)) {
                (Item::Task(..), false) => menu::Target::Task,
                (Item::Task(..), true) => menu::Target::AddTask,
                (Item::Column(_), false) => menu::Target::Column,
                (Item::Column(_), true) => menu::Target::Board,
            },
        };
        menu::items(target, matches!(self.clip, Some(Clip::Tasks(_))), matches!(self.clip, Some(Clip::Column(_))))
    }

    /// Opens the right-click menu for what's under the mouse. The cursor moves there, unless it's in the
    /// selection, which the menu then acts on.
    pub(super) fn open_menu(&mut self, e: &MouseEvent) {
        e.prevent_default();
        if self.editing.is_some() {
            self.commit_edit();
            self.close_edit();
        }
        let cols = self.board.columns.len();
        let item = match layout::hit(&self.layout, self.to_board(self.point(e))) {
            Some(Hit::Task(c, i) | Hit::DeleteTask(c, i)) => Item::Task(c, i),
            Some(Hit::ColumnHeader(c) | Hit::DeleteColumn(c)) => Item::Column(c),
            Some(Hit::AddTask(c)) => Item::Task(c, self.board.columns[c].tasks.len()),
            // Off the columns, the menu is the board's: a column made from it goes at the end.
            Some(Hit::AddColumn) | None => Item::Column(cols),
        };
        let selected = match (self.selected, self.anchor, item) {
            (Some(Item::Task(sc, si)), Some(anchor), Item::Task(c, i)) => sc == c && (anchor.min(si)..=anchor.max(si)).contains(&i),
            _ => false,
        };
        if !selected {
            self.anchor = None;
            self.selected = Some(item);
        }
        let lines = self.offers().into_iter().map(|(label, pick)| page::Item { heading: "", label: label.to_string(), hint: self.hint_of(pick), pick }).collect();
        let (left, top) = (e.client_x() as f64 / self.scale, e.client_y() as f64 / self.scale);
        self.menu.open(lines, (left, top), (self.size.0 - 220.0, HEADER_H + self.size.1));
        self.draw();
    }

    /// Does what the clicked menu item says.
    pub(super) fn pick_menu(&mut self, e: &MouseEvent) {
        if let Some(action) = self.menu.pick(e) {
            self.run(action, None);
        }
        self.draw();
    }

    /// The first key bound to `action`, to hint at beside what the mouse can do.
    fn key_of(&self, action: Action) -> String {
        let keys = |mode| self.keymap.keys(mode, action).into_iter().next();
        let keys = keys(self.mode()).or_else(|| keys(Mode::Normal)).or_else(|| keys(Mode::Visual));
        // Vim keys read as vim writes them; standard ones as keyboards are labelled.
        keys.map(|keys| if self.standard { keymap::spelled(&keys) } else { keys }).unwrap_or_default()
    }

    /// How to run `action` from the keyboard: its first key, or else its name on the command line.
    fn hint_of(&self, action: Action) -> String {
        Some(self.key_of(action)).filter(|keys| !keys.is_empty()).unwrap_or_else(|| format!(":{}", commands::of(action).name))
    }

    /// Labels the header's buttons with the keys that do the same.
    pub(super) fn label_buttons(&self) {
        let hints = [("undo", "Undo", Action::Undo), ("redo", "Redo", Action::Redo)];
        self.header.label(&hints.map(|(name, what, action)| (name, format!("{what} ({})", self.hint_of(action)))));
    }

    /// Fills in the header: how much is on the board, and whether there's anything to undo or redo.
    pub(super) fn fill_header(&self) {
        let counted = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
        let tasks = self.board.columns.iter().map(|column| column.tasks.len()).sum();
        let summary = format!("{} · {}", counted(self.board.columns.len(), "column"), counted(tasks, "task"));
        let able = [("undo", self.history.can_undo()), ("redo", self.history.can_redo())];
        // A board has nowhere to go back to, nothing to fetch and nothing to write: it's kept as you go.
        let hidden = [("back", true), ("refresh", true), ("save", true)];
        self.header.fill(&page::Shows { title: "Kanban", summary: &summary, name: "", picture: "", able: &able, hidden: &hidden, busy: false });
    }

    pub(super) fn press_button(&mut self, e: &MouseEvent) {
        self.menu.close();
        match page::Header::pressed(e).as_deref() {
            Some("undo") => self.run(Action::Undo, None),
            Some("redo") => self.run(Action::Redo, None),
            _ => {}
        }
        self.draw();
    }

    /// Says what a click where the mouse rests does, and the keys for it.
    pub(super) fn set_hint(&mut self) {
        let hint = match self.hover {
            Some(Hit::AddTask(_)) => format!("New task ({})", self.hint_of(Action::InsertBelow)),
            Some(Hit::AddColumn) => format!("New column ({})", self.hint_of(Action::NewColumnAfter)),
            Some(Hit::DeleteTask(..) | Hit::DeleteColumn(_)) => format!("Delete ({})", self.hint_of(Action::Delete)),
            _ => String::new(),
        };
        if hint != self.hint {
            let _ = self.canvas.set_attribute("title", &hint);
            self.hint = hint;
        }
    }
}
