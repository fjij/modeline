//! The parts of the shell that live in the page, not on the canvas: the command line, the panel that edits
//! the config or a comment, the right-click menu, the header and the mouse.

use super::*;

impl App {
    pub(super) fn open_cmd(&mut self, value: &str) {
        self.cmd.open(Asking::Command, value);
        self.show_matches();
    }

    /// Opens the command line to list the keys that do something here. Typing narrows them down.
    pub(super) fn open_help(&mut self) {
        self.cmd.open(Asking::Keys, "");
        self.show_matches();
    }

    pub(super) fn open_search(&mut self) {
        self.cmd.open(Asking::Search, "");
    }

    pub(super) fn close_cmd(&mut self) {
        self.cmd.close();
    }

    /// The command being given something on `line`, and that something so far: for `status In Pro`, the
    /// status command and "In Pro". None while the command itself is being typed.
    fn valued(line: &str) -> Option<(&'static commands::Command, &str)> {
        let (command, rest) = commands::split(line)?;
        // What follows :set keeps a space at its end, which says the field's name is done.
        let rest = if command.action == Action::Set { line.trim_start().split_once(' ').map(|(_, rest)| rest.trim_start()) } else { rest };
        Some((command, rest?)).filter(|(command, _)| matches!(command.takes, Takes::Asks | Takes::Text))
    }

    /// What `value` so far is still being typed: all of it, or for a list of names, the last one.
    fn word<'v>(command: &commands::Command, value: &'v str) -> &'v str {
        match command.action {
            // A field's name, then what it's set to: for several values, the last.
            Action::Set => value.split_once(' ').map_or(value, |(_, to)| to.rsplit(',').next().unwrap_or_default().trim_start()),
            Action::Labels => value.rsplit([' ', ',']).next().unwrap_or_default(),
            Action::Components | Action::Versions => value.rsplit(',').next().unwrap_or_default().trim_start(),
            _ => value,
        }
    }

    /// Fills in the next (`step` 1) or previous (-1) match for what was typed, like vim's wildmenu.
    fn complete(&mut self, step: isize) {
        let fresh = self.cmd.completing.is_none().then(|| self.candidates());
        let Some(name) = self.cmd.step(step, || fresh.unwrap_or_default()) else { return };
        self.cmd.set_value(&Self::filled(&self.cmd.value(), &name));
        self.show_matches();
    }

    /// `line` with the match `name` filled in: a command fills the line, and something a command takes fills
    /// the word being typed, keeping a `-` or `+` before it.
    fn filled(line: &str, name: &str) -> String {
        let Some((command, value)) = Self::valued(line) else { return name.to_string() };
        let word = Self::word(command, value);
        let sign = word.strip_prefix(['-', '+']).map_or("", |_| &word[..1]);
        format!("{}{sign}{name}", &line[..line.len() - word.len()])
    }

    /// What can fill in what's typed: commands, or what the command being typed takes, like the statuses an
    /// issue can move to. Each comes with a note on what it is.
    fn candidates(&self) -> Vec<(String, String)> {
        let line = self.cmd.value();
        let scope = self.scope();
        if self.cmd.helping() {
            let typed = line.to_lowercase();
            let fits = |c: &&commands::Command| (c.fits(scope)) && !self.key_of(c.action).is_empty();
            let has = |c: &&commands::Command| [c.name, c.about, &self.key_of(c.action)].iter().any(|text| text.to_lowercase().contains(&typed));
            // The best match is listed last, so the first command is.
            return commands::COMMANDS.iter().rev().filter(fits).filter(has).map(|c| (c.name.to_string(), c.about.to_string())).collect();
        }
        let Some((command, value)) = Self::valued(&line) else {
            // With nothing typed, what the menu offers for the cursor's row comes first.
            let here = if line.is_empty() && !self.no_cursor { self.offers() } else { Vec::new() };
            let mut found: Vec<(String, String)> = here.into_iter().map(|(label, action)| (commands::of(action).name.to_string(), label.to_string())).collect();
            for command in commands::matching(&line, scope) {
                if !found.iter().any(|(name, _)| name == command.name) {
                    found.push((command.name.to_string(), command.about.to_string()));
                }
            }
            return found;
        };
        let keys = self.focused();
        let issues = || self.shown.values();
        let seen = |list: &dyn Fn(&Issue) -> &Vec<String>| issues().flat_map(list).cloned().collect::<BTreeSet<String>>().into_iter().collect::<Vec<_>>();
        let noted = |names: Vec<String>, note: &str| names.into_iter().map(|name| (name, note.to_string())).collect::<Vec<_>>();
        let options: Vec<(String, String)> = match command.action {
            Action::Status => noted(self.statuses_for(&keys), ""),
            Action::Assign => std::iter::once(("me".to_string(), self.board.me.name.clone())).chain(self.known_people().into_iter().map(|person| (person.name, String::new()))).collect(),
            Action::Sprint => noted(self.known_sprints().into_iter().map(|sprint| sprint.name).chain(["none".to_string()]).collect(), ""),
            Action::Priority => noted(self.board.priorities.clone(), ""),
            Action::Kind | Action::IssueType => {
                let project = keys.iter().find_map(|key| self.edits.get(key)?.new.as_ref()).map(|new| new.project.clone());
                noted(project.and_then(|project| self.types.get(&project).cloned()).unwrap_or_default(), "")
            }
            Action::Tab => self.views.iter().map(|view| (view.title.clone(), view.jql.clone())).collect(),
            Action::Group => noted(Grouping::ALL.iter().map(|(name, _)| name.to_string()).collect(), ""),
            Action::Labels => noted(seen(&|issue| &issue.labels), ""),
            Action::Components => noted(seen(&|issue| &issue.components), ""),
            Action::Versions => noted(seen(&|issue| &issue.versions), ""),
            Action::Layout => noted(vec!["list".into(), "board".into()], ""),
            Action::Keys => noted(vec!["vim".into(), "standard".into()], ""),
            Action::Set => self.settable(&keys, value),
            Action::Theme => noted(modeline::theme::names().into_iter().map(str::to_string).collect(), ""),
            // A colour's name, then the colour.
            Action::Color if !value.trim_start().contains(' ') => noted(modeline::theme::COLORS.iter().map(|name| name.to_string()).collect(), ""),
            Action::Filter => vec![("assignee:me".into(), "yours".into()), ("assignee:none".into(), "nobody's".into()), ("label:".into(), "with a label".into()), ("status:".into(), "in a status".into()), ("sprint:".into(), "in a sprint".into()), ("priority:".into(), "of a priority".into()), ("type:".into(), "of a type".into())],
            _ => Vec::new(),
        };
        let word = Self::word(command, value).trim_start_matches(['-', '+']).to_lowercase();
        options.into_iter().filter(|(name, note)| name.to_lowercase().contains(&word) || note.to_lowercase().contains(&word)).collect()
    }

    /// What can follow `:set`: the fields of the first of `keys` that can be set, each with what it holds,
    /// then for the field named, the values Jira allows or the people known.
    fn settable(&self, keys: &[String], value: &str) -> Vec<(String, String)> {
        let detail = keys.first().and_then(|key| self.details.get(key));
        let metas = || detail.into_iter().flat_map(|detail| &detail.meta);
        let Some((field, _)) = value.split_once(' ') else {
            let own = ["summary", "description", "status", "assignee", "priority", "sprint", "labels", "components", "fix-versions"].map(|name| (name.to_string(), String::new()));
            return own.into_iter().chain(metas().map(|meta| (meta.slug(), detail.map(|detail| detail.has(&meta.id)).unwrap_or_default()))).collect();
        };
        match metas().find(|meta| meta.slug() == field.to_lowercase()) {
            Some(meta) if matches!(meta.kind, model::Kind::User | model::Kind::Users) => self.known_people().into_iter().map(|person| (person.name, String::new())).collect(),
            Some(meta) => meta.allowed.iter().map(|named| (named.name.clone(), String::new())).collect(),
            None => Vec::new(),
        }
    }

    /// Asks Jira for the people an issue can go to whose names fit the word typed after :assign.
    pub(super) fn look_up_people(&mut self) {
        let line = self.cmd.value();
        // Or after :set and a field that takes people.
        let people = |(command, value): &(&commands::Command, &str)| match command.action {
            Action::Assign => true,
            Action::Set => !self.settable(&self.focused(), value).is_empty() && self.settable(&self.focused(), value) == self.settable(&self.focused(), "reporter "),
            _ => false,
        };
        let Some(word) = Self::valued(&line).filter(people).map(|(command, value)| Self::word(command, value).trim().to_string()) else { return };
        let Some(key) = self.focused().into_iter().next() else { return };
        if word.is_empty() || word == self.people.0 {
            return;
        }
        let proxy = self.proxy.clone();
        spawn_local(async move {
            let found = api::call(&proxy, "GET", &jira::people_path(&key, &word), None).await;
            with_app(|app| {
                // Answers can come back out of order; only the one for what's typed now counts.
                let typed = app.cmd.value();
                if Self::valued(&typed).map(|(command, value)| Self::word(command, value).trim()) == Some(&word) {
                    app.people = (word, found.map(|text| jira::people(&text)).unwrap_or_default());
                    if app.cmd.completing.is_none() {
                        app.show_matches();
                    }
                }
            })
        });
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
        let word = valued.map_or(line.as_str(), |(command, value)| Self::word(command, value)).trim_start_matches(['-', '+']);
        let best = matches.first().filter(|_| self.cmd.completing.is_none() && !line.is_empty()).map(|(name, _)| name.as_str());
        self.cmd.show(&matches, usage, &page::ghost(word, best, true), |name| page::Extra { keys: keys(name), picture: String::new() });
    }

    /// A click on a listed command runs it. A click on something a command takes fills it in, and runs the
    /// command if that's all it takes.
    pub(super) fn pick_match(&mut self, e: &MouseEvent) {
        let Some(name) = page::CommandLine::clicked(e) else { return };
        let line = Self::filled(&self.cmd.value(), &name);
        let more = Self::valued(&line).is_some_and(|(command, _)| matches!(command.action, Action::Labels | Action::Components | Action::Versions | Action::Filter));
        if more {
            self.cmd.set_value(&line);
            self.cmd.completing = None;
            self.show_matches();
        } else {
            self.close_cmd();
            self.command(&line);
        }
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
                // The same goes for part of a subcommand's word.
                let named = line.is_empty() || line.contains(' ') || commands::named(&line).is_some();
                let sub = line.split_once(' ').is_some_and(|(head, rest)| {
                    commands::subs(head).next().is_some() && commands::split(&line).is_some_and(|(command, _)| command.takes == Takes::Count && !command.name.contains(' ')) && rest.parse::<usize>().is_err()
                });
                let line = self.candidates().into_iter().next().filter(|_| !named || sub).map_or(line, |(name, _)| name);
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
                    // Through `run`, so the jump goes in the jump list.
                    self.run(Action::SearchNext, None);
                }
            }
            // Like vim, Esc cancels a search.
            "Escape" => self.close_cmd(),
            "Backspace" if self.cmd.value().is_empty() => self.close_cmd(),
            _ => return,
        }
        self.draw();
    }

    pub(super) fn open_config(&mut self) {
        self.editing = Editing::Config;
        self.panel.open("Config", &self.rc, &rc::paint);
    }

    /// Opens the panel to write a comment on `keys`, or to change the draft `replaces`, which says `text`.
    pub(super) fn open_comment(&mut self, keys: Vec<String>, replaces: Option<usize>, text: &str) {
        let on = match keys.as_slice() {
            [key] => key.clone(),
            keys => format!("{} issues", keys.len()),
        };
        self.editing = Editing::Comment { keys, replaces };
        self.panel.open(&format!("Comment on {on}"), text, &page::plain);
    }

    fn close_panel(&mut self) {
        self.panel.close();
        let _ = self.canvas.focus();
    }

    /// Keeps what the panel holds: a config, if it reads (an empty one is the usual one), or a comment.
    fn save_panel(&mut self) {
        let text = self.panel.value();
        if let Editing::Rich { key, what, kept } = &self.editing {
            // Text that would lose a mention or an attachment, or that Jira can't take, isn't kept: the
            // panel stays open and says why.
            let rich = Rich { markdown: text.trim().to_string(), kept: kept.clone() };
            if let Err(why) = rich.doc() {
                return self.panel.fail(&why, &page::plain);
            }
            let (key, what) = (key.clone(), what.clone());
            self.set_rich(&key, what, rich);
            self.close_panel();
            return self.draw();
        }
        if let Editing::Comment { keys, replaces } = &self.editing {
            let (keys, replaces) = (keys.clone(), *replaces);
            self.set_draft(&keys, replaces, &text);
            self.close_panel();
            return self.draw();
        }
        let text = Some(text).filter(|text| !text.trim().is_empty()).unwrap_or(rc::DEFAULT.to_string());
        // Through `set_config`, so undo goes back to the config before this one and no further.
        match read_rc(&text) {
            Ok(_) => {
                self.set_config(text);
                self.close_panel();
                self.draw();
            }
            Err(err) => self.panel.fail(&err, &rc::paint),
        }
    }

    /// Paints the panel's text behind where it's typed: a config's in colour, a comment's plain.
    pub(super) fn paint_panel(&self) {
        match self.editing {
            Editing::Config => self.panel.paint(&rc::paint),
            Editing::Comment { .. } | Editing::Rich { .. } => self.panel.paint(&page::plain),
        }
    }

    /// Does what a key or button of the panel asks for.
    pub(super) fn ask_panel(&mut self, ask: Option<page::Ask>) {
        match ask {
            Some(page::Ask::Save) => self.save_panel(),
            Some(page::Ask::Close) => self.close_panel(),
            None => {}
        }
    }

    /// Asks for a new issue's summary on the command line. The issue goes in `group`, or with none, in the
    /// cursor's group.
    pub(super) fn start_new(&mut self, group: Option<Group>) {
        self.open_cmd("new ");
        self.new_in = group;
    }

    /// What the menu offers for the cursor's row or card: what can be done there, each with its label.
    fn offers(&self) -> Vec<(&'static str, Action)> {
        let target = match &self.screen {
            Screen::Main if self.on_strip => None,
            // A column with no card is still somewhere to make an issue.
            Screen::Main if self.boarded() => Some(self.card_key(self.board_at).map_or(menu::Target::Column, |key| menu::Target::Issue { open: false, new: model::is_new(key) })),
            Screen::Main => self.list_rows.rows.get(self.list_at.row).map(|row| match row {
                ListRow::Group(_) => menu::Target::Heading,
                ListRow::Item(..) => menu::Target::Issue { open: false, new: false },
            }),
            Screen::Issue(_) => self.laid.rows.rows.get(self.at().row).map(|row| match row {
                IssueRow::Title => menu::Target::Issue { open: true, new: matches!(&self.screen, Screen::Issue(key) if model::is_new(key)) },
                IssueRow::Field(field) => menu::Target::Field(*field),
                IssueRow::Description | IssueRow::Comments | IssueRow::Author(_) => menu::Target::Heading,
                IssueRow::Draft(_) | IssueRow::DraftLine(..) => menu::Target::Draft,
                IssueRow::Compose => menu::Target::Compose,
                IssueRow::Text(..) | IssueRow::Empty | IssueRow::Extra(_) => menu::Target::Other,
            }),
        };
        target.map(menu::items).unwrap_or_default()
    }

    /// The menu's lines for where the cursor is: on the strip, the showing view's; else what its row offers.
    fn menu_items(&self) -> Vec<menu::Item> {
        match self.view().filter(|_| self.striped()) {
            Some(view) => menu::tab_items(view.board, view.group),
            None => self.offers().into_iter().map(|(label, action)| (label.to_string(), action, "")).collect(),
        }
    }

    /// Opens the right-click menu for what's under the mouse. The cursor moves there, unless it's in the
    /// selection, which the menu then acts on.
    pub(super) fn open_menu(&mut self, e: &MouseEvent) {
        e.prevent_default();
        let (x, y) = self.mouse(e);
        let (left, top) = (e.client_x() as f64 / self.scale, e.client_y() as f64 / self.scale);
        let selected = |at: &Cursor, i: usize| at.anchor.is_some() && at.range().contains(&i);
        let strip = self.strip.bar.at(x, y).filter(|_| self.screen == Screen::Main);
        self.on_strip = strip.is_some();
        match self.screen.clone() {
            // On the strip, the menu is for the tab under the mouse, which shows, or else the showing one.
            Screen::Main if strip.is_some() => {
                if let Some(Strip::Tab(tab)) = strip {
                    self.show_tab(tab);
                }
            }
            Screen::Main if self.boarded() => match self.card_under(x, y) {
                Some(card) => {
                    if !self.selected_cards().is_some_and(|(c, cards)| c == card.0 && cards.contains(&card.1)) {
                        self.board_anchor = None;
                        self.move_board(card);
                    }
                }
                // Off the cards, the menu is the column's: a new issue made from it goes there.
                None => {
                    let w = view::column_w(self.size.0, self.columns.len());
                    let Some(column) = view::column_at(self.columns.len(), w, x + self.board_scroll.0).filter(|_| y >= view::TABS_H) else { return };
                    let items = vec![page::Item { heading: "", label: "New issue…".to_string(), hint: self.hint_of(Action::New), pick: (Action::New, "") }];
                    self.menu.open(items, (left, top), (self.size.0 - 260.0, HEADER_H + self.size.1));
                    self.new_in = Some(self.columns[column].group.clone());
                    return self.draw();
                }
            },
            Screen::Main => {
                let Some(row) = self.list_row_under(y) else { return };
                if !selected(&self.list_at, row) {
                    self.list_at.anchor = None;
                    self.move_list(row);
                }
            }
            Screen::Issue(key) => {
                let Some(Hit::Arrow(row) | Hit::Details(row) | Hit::Link(row, _) | Hit::Row(row)) = self.issue_hit(x, y) else { return };
                if !selected(self.at(), row) {
                    self.at_mut().anchor = None;
                    self.move_issue(&key, row);
                }
            }
        }
        self.no_cursor = false;
        let items = self.menu_items();
        if items.is_empty() {
            self.close_menu();
            return self.draw();
        }
        // A line that gives its command something says so, where the others show their keys.
        let hint = |pick: Action, arg: &str| if arg.is_empty() { self.hint_of(pick) } else { format!(":{} {arg}", commands::of(pick).name) };
        let lines = items.into_iter().map(|(label, pick, arg)| page::Item { heading: menu::heading(pick), label, hint: hint(pick, arg), pick: (pick, arg) }).collect();
        self.menu.open(lines, (left, top), (self.size.0 - 260.0, HEADER_H + self.size.1));
        self.draw();
    }

    pub(super) fn close_menu(&mut self) {
        self.menu.close();
    }

    /// Does what the clicked menu item says.
    pub(super) fn pick_menu(&mut self, e: &MouseEvent) {
        // A new issue asked for from a column's menu goes in that column.
        let asked_in = self.new_in.take();
        match self.menu.pick(e) {
            Some((Action::New, _)) => self.start_new(asked_in),
            Some((action, "")) => self.run(action, None),
            Some((action, arg)) => self.say(action, arg),
            None => {}
        }
        self.draw();
    }

    /// The first key bound to `action`, to hint at beside what the mouse can do.
    fn key_of(&self, action: Action) -> String {
        let keys = |mode| self.keys().keys(mode, action).into_iter().next();
        let keys = keys(self.mode()).or_else(|| keys(Mode::Normal)).or_else(|| keys(Mode::Visual));
        // Vim keys read as vim writes them; standard ones as keyboards are labelled.
        keys.map(|keys| if self.standard { keymap::spelled(&keys) } else { keys }).unwrap_or_default()
    }

    /// How to run `action` from the keyboard: its first key, or else its name on the command line.
    fn hint_of(&self, action: Action) -> String {
        Some(self.key_of(action)).filter(|keys| !keys.is_empty()).unwrap_or_else(|| format!(":{}", commands::of(action).name))
    }

    /// Labels the toolbar's buttons with the keys that do the same.
    pub(super) fn label_buttons(&self) {
        let hints = [
            ("back", "Back to the views", Action::Back),
            ("undo", "Undo", Action::Undo),
            ("redo", "Redo", Action::Redo),
            ("layout", if self.boarded() { "Show this view as a list" } else { "Show this view as a board" }, Action::Layout),
            ("refresh", "Refresh from Jira", Action::Refresh),
            ("save", "Write your edits to Jira", Action::Write),
        ];
        self.header.label(&hints.map(|(name, what, action)| (name, format!("{what} ({})", self.hint_of(action)))));
    }

    /// Fills in the header: where you are, how much there is and what's waiting to be written, and who you are.
    pub(super) fn fill_header(&self) {
        let pending = self.to_write().iter().map(Vec::len).sum::<usize>();
        let (title, refreshing) = match &self.screen {
            Screen::Main => ("Jira", self.loading.contains(VIEWS)),
            Screen::Issue(key) if model::is_new(key) => ("New issue", false),
            Screen::Issue(key) => (key.as_str(), self.loading.contains(key)),
        };
        let notes = [
            (self.screen == Screen::Main && !self.filter.is_empty(), format!("only {}", self.filter)),
            (pending > 0, format!("{pending} to write")),
            (refreshing, "refreshing…".into()),
        ];
        let summary = notes.into_iter().filter(|(on, _)| *on).map(|(_, note)| note).collect::<Vec<_>>().join(" · ");
        let me = &self.board.me;
        // Undo, redo and save are greyed out while there's nothing for them to do. Only an issue has
        // somewhere to go back to, and only the views have a layout.
        let able = [("undo", self.history.can_undo()), ("redo", self.history.can_redo()), ("save", pending > 0)];
        let hidden = [("back", self.screen == Screen::Main), ("layout", self.screen != Screen::Main)];
        self.header.fill(&page::Shows { title, summary: &summary, name: &me.name, picture: &me.avatar, able: &able, hidden: &hidden, busy: refreshing });
    }

    /// Shows the plan's buttons while it waits for an answer: to write it, or once it's done, to close it.
    pub(super) fn place_plan_buttons(&self) {
        let answerable = self.plan.as_ref().filter(|plan| !plan.started || plan.finished()).map(|plan| (plan.ops.len(), plan.started));
        self.header.place_plan_buttons(answerable, self.size, HEADER_H);
    }

    pub(super) fn press_button(&mut self, e: &MouseEvent) {
        self.close_menu();
        match page::Header::pressed(e).as_deref() {
            Some("back" | "cancel") => self.run(Action::Back, None),
            Some("undo") => self.run(Action::Undo, None),
            Some("redo") => self.run(Action::Redo, None),
            Some("layout") => self.run(Action::Layout, None),
            Some("refresh") => self.run(Action::Refresh, None),
            Some("save" | "write") => self.run(Action::Write, None),
            // A click on the header itself, not on a button, selects nothing.
            _ => self.hide_cursor(),
        }
        self.draw();
    }

    /// Shows `what` when the mouse rests on the canvas: what a click there does, and the keys for it.
    fn set_hint(&mut self, what: &str, action: Option<Action>) {
        let hint = match action.map(|a| self.hint_of(a)) {
            Some(keys) => format!("{what} ({keys})"),
            None => what.to_string(),
        };
        if hint != self.hint {
            let _ = self.canvas.set_attribute("title", &hint);
            self.hint = hint;
        }
    }

    /// Where the mouse is on the canvas, in the units things are laid out in.
    fn mouse(&self, e: &MouseEvent) -> (f64, f64) {
        (e.offset_x() as f64 / self.scale, e.offset_y() as f64 / self.scale)
    }

    /// The list's row at `y` down the screen, if there's one there.
    pub(super) fn list_row_under(&self, y: f64) -> Option<usize> {
        let at = y + self.list_at.scroll;
        let row = self.list_rows.first_below(at);
        (row < self.list_rows.rows.len() && y >= view::TABS_H && at >= view::TOP_H && at < self.list_rows.height).then_some(row)
    }

    /// The board's column and card at a place on the screen.
    fn card_under(&self, x: f64, y: f64) -> Option<(usize, usize)> {
        let w = view::column_w(self.size.0, self.columns.len());
        view::card_at(&self.columns, w, x + self.board_scroll.0, y + self.board_scroll.1).filter(|_| y >= view::TABS_H)
    }

    /// The board column whose button for a new issue is at a place on the screen.
    fn new_under(&self, x: f64, y: f64) -> Option<usize> {
        let w = view::column_w(self.size.0, self.columns.len());
        view::new_at(self.columns.len(), w, x + self.board_scroll.0, y + self.board_scroll.1).filter(|_| self.on_board() && self.plan.is_none() && y >= view::TABS_H)
    }

    /// Picks up the issues `keys` with the mouse at (`x`, `y`): the list's `rows`, or the board's `cards`,
    /// from where the one pressed sits on screen. A view that isn't grouped has nowhere to drop them.
    fn pick_up(&mut self, keys: Vec<String>, rows: Vec<usize>, cards: Vec<(usize, usize)>, from: [f64; 4], (x, y): (f64, f64)) {
        let Some(first) = keys.first().and_then(|key| self.shown.get(key)) else { return };
        if self.view().is_some_and(|view| view.group != Grouping::None) {
            let label = format!("{}  {}", first.key, first.summary);
            self.carry = Some(Carry { keys, rows, cards, from, down: (x, y), now: (x, y), since: None, label });
        }
    }

    /// What a click at a place on the screen lands on in the open issue.
    fn issue_hit(&self, x: f64, y: f64) -> Option<Hit> {
        let at = y + self.at().scroll;
        let i = self.laid.rows.first_below(at);
        let row = *self.laid.rows.rows.get(i).filter(|_| at < self.laid.rows.height)?;
        let folds = matches!(row, IssueRow::Description | IssueRow::Comments);
        if folds && x < render::ARROW_W {
            return Some(Hit::Arrow(i));
        }
        let text_x = if matches!(row, IssueRow::Text(0, _)) { view::TEXT_X } else { view::COMMENT_X };
        let line = self.laid.lines.get(i).and_then(Option::as_ref).filter(|_| matches!(row, IssueRow::Text(..)));
        let under = |span: &&modeline::markdown::Span| text_x + span.x <= x && x < text_x + span.x + span.w;
        match line {
            Some(line) if line.details.is_some() => Some(Hit::Details(i)),
            Some(line) => match line.spans.iter().find(under).and_then(|span| span.url.clone()) {
                Some(url) => Some(Hit::Link(i, url)),
                None => Some(Hit::Row(i)),
            },
            None => Some(Hit::Row(i)),
        }
    }

    /// Whether this press on `target` is the second of a double click. Presses are counted in pairs, so two
    /// double clicks in a row are two, not a double and a triple. A press on something else starts over.
    fn doubled(&mut self, e: &MouseEvent, target: usize) -> bool {
        let same = self.pressed.replace(target) == Some(target);
        same && e.detail() % 2 == 0
    }

    pub(super) fn click(&mut self, e: &MouseEvent) {
        self.close_menu();
        // A click selects what it lands on, or nothing when it lands on nothing.
        self.no_cursor = false;
        // The mouse's other buttons are the browser's: back and forward go through its history, which the
        // page follows.
        if e.button() != 0 {
            return;
        }
        let (x, y) = self.mouse(e);
        // While the plan is up, a click picks one of its calls.
        if let Some(plan) = &mut self.plan {
            if let Some(i) = render::plan_hit(self.size, plan.ops.len(), plan.cursor, (x, y)) {
                plan.cursor = i;
            }
            let at = plan.cursor;
            self.opening = self.doubled(e, at);
            return self.draw();
        }
        // On the strip, every click on a tab shows its view and picks the tab up, to move it; the button after
        // the tabs adds a view; and a double click on the filter edits it.
        let strip = if self.screen == Screen::Main { self.strip.press(x, y) } else { None };
        self.on_strip = strip.is_some();
        match strip {
            Some(Strip::Tab(tab)) => {
                self.show_tab(tab);
                self.pressed = None;
            }
            Some(Strip::Plus) => {
                // Keeps the keyboard in the command line it opens.
                e.prevent_default();
                self.pressed = None;
                self.run(Action::View, None);
            }
            // An arrow scrolls the tabs on every click.
            Some(Strip::Back | Strip::Forward) => {
                self.on_strip = false;
                self.pressed = None;
            }
            Some(Strip::Filter) => self.opening = self.doubled(e, usize::MAX),
            Some(Strip::Gap) | None => {}
        }
        if strip.is_some() {
            return self.draw();
        }
        // The button at the end of a board column's heading makes an issue there, on every click.
        if let Some(column) = self.new_under(x, y) {
            e.prevent_default();
            self.pressed = None;
            self.start_new(Some(self.columns[column].group.clone()));
            return self.draw();
        }
        match self.screen.clone() {
            Screen::Main if self.boarded() => match self.card_under(x, y) {
                Some(card) => {
                    // A shift-click in the cursor's column selects from the cursor to here, like visual mode;
                    // in another column it starts over. A press inside the selection keeps it, to drag it.
                    let inside = self.selected_cards().is_some_and(|(c, cards)| c == card.0 && cards.contains(&card.1)) && !e.shift_key();
                    if !inside {
                        let (c, i) = self.board_at;
                        self.board_anchor = if e.shift_key() && c == card.0 { self.board_anchor.or(Some(i)) } else { None };
                        self.move_board(card);
                    }
                    // Cards are told apart by their place, across columns.
                    let place = card.0 * 100_000 + card.1;
                    self.opening = self.doubled(e, place);
                    self.drag = (!e.shift_key()).then_some(place);
                    let cards: Vec<(usize, usize)> = match self.selected_cards().filter(|_| inside) {
                        Some((c, cards)) => cards.map(|i| (c, i)).collect(),
                        None => vec![card],
                    };
                    let keys: Vec<String> = cards.iter().filter_map(|&card| self.card_key(card).cloned()).collect();
                    let w = view::column_w(self.size.0, self.columns.len());
                    let from = [view::column_x(card.0, w) - self.board_scroll.0, view::card_y(card.1) - self.board_scroll.1, w, view::CARD_H];
                    if !e.shift_key() {
                        self.pick_up(keys, Vec::new(), cards, from, (x, y));
                    }
                }
                None => self.hide_cursor(),
            },
            Screen::Main => match self.list_row_under(y) {
                Some(row) => {
                    // A shift-click selects from the cursor to here, like visual mode. A press inside the
                    // selection keeps it, to drag it: letting go without dragging selects just that row.
                    let inside = self.list_at.anchor.is_some() && self.list_at.range().contains(&row) && !e.shift_key();
                    if !inside {
                        self.list_at.anchor = if e.shift_key() { self.list_at.anchor.or(Some(self.list_at.row)) } else { None };
                        self.move_list(row);
                    }
                    // Every click on a heading's arrow folds it, however fast they come. Anything else opens
                    // on a double click.
                    if matches!(self.list_rows.rows[row], ListRow::Group(_)) && x < render::ARROW_W {
                        self.fold_list(Action::Fold);
                        self.pressed = None;
                    } else {
                        self.opening = self.doubled(e, row);
                        self.drag = (!e.shift_key()).then_some(row);
                        // The issue pressed is picked up, with the rest of the selection if it's in it.
                        let rows: Vec<usize> = if inside { self.list_at.range().filter(|&row| self.key_at(row).is_some()).collect() } else { vec![row] };
                        let keys: Vec<String> = rows.iter().filter_map(|&row| self.key_at(row).cloned()).collect();
                        let from = [4.0, self.list_rows.tops[row] - self.list_at.scroll, self.size.0 - 8.0, self.list_rows.h(row)];
                        if !e.shift_key() && self.key_at(row).is_some() {
                            self.pick_up(keys, rows, Vec::new(), from, (x, y));
                        }
                    }
                }
                None => self.hide_cursor(),
            },
            Screen::Issue(key) => match self.issue_hit(x, y) {
                // What one click acts on does so on every click, however fast they come. The rest is selected,
                // and a double click does what Enter does there.
                Some(Hit::Arrow(row)) => {
                    self.at_mut().anchor = None;
                    self.move_issue(&key, row);
                    self.fold_issue(&key, Action::Fold);
                }
                Some(Hit::Details(row)) | Some(Hit::Link(row, _)) => {
                    self.at_mut().anchor = None;
                    self.move_issue(&key, row);
                    let on = self.laid.rows.rows[row];
                    self.open_row(&key, row, on);
                }
                Some(Hit::Row(row)) => {
                    let at = self.at_mut();
                    at.anchor = if e.shift_key() { at.anchor.or(Some(at.row)) } else { None };
                    self.move_issue(&key, row);
                    self.drag = Some(row);
                    self.opening = self.doubled(e, row);
                }
                None => self.hide_cursor(),
            },
        }
        self.draw();
    }

    /// The button's up. A tab that was moved lands where it is, issues the mouse picked up and moved go into
    /// the group they're over, and a double click opens what it was on.
    pub(super) fn mouse_up(&mut self) {
        let pressed = self.drag.take();
        let target = self.drop_target().cloned();
        if let Some((tab, slot)) = self.strip.release() {
            self.move_view(slot as isize - tab as isize);
            return self.draw();
        }
        match self.carry.take() {
            Some(carry) if carry.since.is_some() => {
                self.opening = false;
                match target {
                    Some(group) => self.move_to_group(&carry.keys, &group),
                    None => self.message.clear(),
                }
            }
            // A click inside the selection that didn't drag it selects just that row or card.
            _ if self.screen != Screen::Main => {}
            _ if self.boarded() => {
                if let Some(place) = pressed.filter(|_| self.board_anchor.is_some()) {
                    self.board_anchor = None;
                    self.move_board((place / 100_000, place % 100_000));
                }
            }
            _ => {
                if let Some(row) = pressed.filter(|row| self.list_at.anchor.is_some() && self.list_at.range().contains(row) && *row < self.list_rows.rows.len()) {
                    self.list_at.anchor = None;
                    self.move_list(row);
                }
            }
        }
        if std::mem::take(&mut self.opening) {
            self.run(Action::Open, None);
        }
        self.draw();
    }

    /// Drags select rows; what a click would act on is washed over and shows a pointer; and the issue under
    /// the mouse is fetched ahead of a click.
    /// The row at a place on the screen, of those whose text can go round.
    fn live_under(&self, x: f64, y: f64) -> Option<LiveRow> {
        match &self.screen {
            Screen::Main if y < view::TABS_H => match self.strip.bar.at(x, y) {
                Some(Strip::Tab(tab)) => Some(LiveRow::Tab(tab)),
                _ => None,
            },
            Screen::Main if self.boarded() => self.card_under(x, y).map(|(c, i)| LiveRow::Card(c, i)),
            Screen::Main => self.list_row_under(y).map(LiveRow::List),
            Screen::Issue(_) => {
                let at = y + self.at().scroll;
                Some(self.laid.rows.first_below(at)).filter(|&row| row < self.laid.rows.rows.len() && at < self.laid.rows.height).map(LiveRow::Issue)
            }
        }
    }

    pub(super) fn mouse_move(&mut self, e: &MouseEvent) {
        let (x, y) = self.mouse(e);
        // The row under the mouse is live: its long text goes round.
        let on = self.live_under(x, y);
        if on != self.mouse_on {
            self.mouse_on = on;
            self.draw();
        }
        let down = e.buttons() & 1 == 1;
        let (mut arrow, mut hover, mut pointer) = (None, None, false);
        let mut over = None;
        // Issues the mouse picked up follow it, once it has moved far enough to mean it.
        if let Some(carry) = self.carry.as_mut().filter(|_| down) {
            carry.now = (x, y);
            if carry.since.is_none() && (x - carry.down.0).hypot(y - carry.down.1) > 4.0 {
                carry.since = Some(js_sys::Date::now());
            }
            if carry.since.is_some() {
                self.set_hint("", None);
                return self.draw();
            }
        }
        // A tab the mouse picked up follows it along the strip.
        if down && self.strip.drag_to(x) {
            self.set_hint("", None);
            return self.draw();
        }
        // What one click acts on is washed over: a tab, the button that adds a view, and the arrows.
        let (strip, changed) = self.strip.point((self.screen == Screen::Main && self.plan.is_none()).then_some((x, y)));
        let acts = self.strip.hover;
        if changed {
            self.draw();
        }
        match self.screen.clone() {
            _ if self.plan.is_some() => {}
            Screen::Main if strip.is_some() => {
                pointer = acts.is_some();
                match strip {
                    Some(Strip::Plus) => self.set_hint("Add a view", Some(Action::View)),
                    Some(Strip::Filter) => self.set_hint("Double-click to edit the filter", Some(Action::EditView)),
                    Some(Strip::Back | Strip::Forward) => self.set_hint("More views", None),
                    _ => self.set_hint("", None),
                }
            }
            Screen::Main if self.boarded() => {
                over = self.card_under(x, y).and_then(|card| self.card_key(card).cloned());
                pointer = self.new_under(x, y).is_some();
                self.set_hint(if pointer { "New issue here" } else { "" }, pointer.then_some(Action::New));
            }
            Screen::Main => {
                let row = self.list_row_under(y);
                over = row.and_then(|row| self.key_at(row).cloned());
                let heading = row.filter(|&row| matches!(self.list_rows.rows[row], ListRow::Group(_)));
                arrow = heading.filter(|_| x < render::ARROW_W);
                pointer = arrow.is_some();
                match (arrow, heading) {
                    (Some(_), _) => self.set_hint("Fold or unfold", Some(Action::Fold)),
                    (None, Some(_)) => self.set_hint("Double-click to fold or unfold", Some(Action::Fold)),
                    (None, None) => self.set_hint("", None),
                }
            }
            Screen::Issue(_) => {
                let hit = self.issue_hit(x, y);
                // A line of text is as tall as its row, and a link as wide as its words.
                let washed = |i: usize, from: f64, w: f64| Some((i, [from, 0.0, w, self.laid.rows.h(i)]));
                let spans = |i: usize| self.laid.lines.get(i).and_then(Option::as_ref).map(|line| line.spans.as_slice()).unwrap_or_default();
                let text_x = |i: usize| if matches!(self.laid.rows.rows[i], IssueRow::Text(0, _)) { view::TEXT_X } else { view::COMMENT_X };
                match &hit {
                    Some(Hit::Arrow(i)) => {
                        arrow = Some(*i);
                        self.set_hint("Fold or unfold", Some(Action::Fold));
                    }
                    Some(Hit::Details(i)) => {
                        let (from, to) = (spans(*i).first().map_or(0.0, |span| span.x), spans(*i).last().map_or(0.0, |span| span.x + span.w));
                        hover = washed(*i, text_x(*i) + from, to - from);
                        self.set_hint("Open or close", Some(Action::Open));
                    }
                    Some(Hit::Link(i, url)) => {
                        let span = spans(*i).iter().find(|span| span.url.as_ref() == Some(url) && text_x(*i) + span.x <= x && x < text_x(*i) + span.x + span.w);
                        hover = span.and_then(|span| washed(*i, text_x(*i) + span.x, span.w));
                        self.set_hint("", None);
                    }
                    _ => self.set_hint("", None),
                }
                pointer = arrow.is_some() || hover.is_some();
                if let (true, Some(start), Some(Hit::Row(row))) = (down, self.drag, hit) {
                    let at = self.at_mut();
                    if row != start || at.anchor.is_some() {
                        at.anchor = Some(start);
                        at.row = row;
                        self.draw();
                    }
                }
            }
        }
        if let Some(key) = over {
            self.ensure_issue(&key);
        }
        let _ = self.canvas.style().set_property("cursor", if pointer { "pointer" } else { "default" });
        let new = self.new_under(x, y);
        if (arrow, hover, new) != (self.hover_arrow, self.hover, self.hover_new) {
            (self.hover_arrow, self.hover, self.hover_new) = (arrow, hover, new);
            self.draw();
        }
    }

    pub(super) fn wheel(&mut self, e: &WheelEvent) {
        e.prevent_default();
        let view_h = self.view_h();
        // Over the strip, the wheel scrolls the tabs, whichever way it turns.
        if self.screen == Screen::Main && self.mouse(e).1 < view::TABS_H {
            self.strip.scroll_to(self.strip.bar.scroll + e.delta_x() + e.delta_y());
            return self.draw();
        }
        if self.on_board() {
            let w = view::column_w(self.size.0, self.columns.len());
            let (board_w, board_h) = view::board_size(&self.columns, w);
            // Shift turns the wheel sideways, as it does elsewhere.
            let (dx, dy) = if e.shift_key() { (e.delta_y(), 0.0) } else { (e.delta_x(), e.delta_y()) };
            let (sx, sy) = self.board_scroll;
            self.board_scroll = ((sx + dx).clamp(0.0, (board_w - self.size.0).max(0.0)), (sy + dy).clamp(0.0, (board_h - view_h).max(0.0)));
            return self.draw();
        }
        let height = if self.screen == Screen::Main { self.list_rows.height } else { self.laid.rows.height };
        let at = self.at_mut();
        at.scroll = (at.scroll + e.delta_y()).clamp(0.0, (height - view_h).max(0.0));
        // The wheel already scrolls smoothly, so what's drawn follows it exactly.
        let scroll = at.scroll;
        match &self.screen {
            Screen::Main => self.list_anim.scroll = scroll,
            Screen::Issue(_) => self.issue_anim.scroll = scroll,
        }
        self.draw();
    }
}
