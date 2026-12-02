//! Imperative shell: DOM events in, board changes and canvas draws out.

mod anim;
mod keymap;
mod layout;
mod model;
mod nav;
mod render;

use std::cell::RefCell;

use wasm_bindgen::prelude::*;
use web_sys::{
    CanvasRenderingContext2d, Element, Event, EventTarget, HtmlCanvasElement, HtmlElement, HtmlTextAreaElement,
    KeyboardEvent, MouseEvent, PointerEvent, Storage, WheelEvent,
};

use anim::Anim;
use keymap::{Action, Keymap, Mode};
use vimkeys::{Fed, History, Typed};
use layout::{Hit, Layout, Rect, FONT, GAP, LINE_H, ROW_H};
use model::{Board, Clip, Item, Target};
use render::{Dragged, Scene, Theme};

const BOARD_KEY: &str = "kanban.board";
const KEYMAP_KEY: &str = "kanban.keymap";
const DRAG_THRESHOLD: f64 = 4.0;
/// How long to wait for the next key when a sequence is also a prefix of a longer one (vim's timeoutlen).
const SEQUENCE_TIMEOUT_MS: i32 = 1000;

#[derive(Clone, Copy, PartialEq)]
enum Edit {
    /// Insertion index.
    NewColumn(usize),
    /// Column and insertion index.
    NewTask(usize, usize),
    Rename(Item),
    Search,
}

/// Where the caret starts when the editor opens.
#[derive(Clone, Copy)]
enum Caret {
    All,
    Start,
    End,
}

/// Positions are in screen coordinates.
struct Drag {
    item: Item,
    grab: (f64, f64),
    start: (f64, f64),
    pos: (f64, f64),
    active: bool,
}

struct App {
    canvas: HtmlCanvasElement,
    ctx: CanvasRenderingContext2d,
    input: HtmlTextAreaElement,
    keymap_panel: HtmlElement,
    keymap_text: HtmlTextAreaElement,
    keymap_error: Element,
    /// Animation-frame callback that runs `App::tick`.
    tick: js_sys::Function,
    /// Timer callback that runs `App::sequence_timeout`.
    timeout: js_sys::Function,
    timeout_id: Option<i32>,
    theme: &'static Theme,
    board: Board,
    history: History<Board>,
    keymap: Keymap,
    /// The keys typed so far of an unfinished sequence, and the count typed before it.
    typed: Typed,
    /// Register for delete, yank and paste.
    clip: Option<Clip>,
    /// The last repeatable change and its count, for `.`.
    last_change: Option<(Action, Option<usize>)>,
    search: Option<String>,
    /// Whether to highlight matches of `search`, like vim's hlsearch.
    highlight: bool,
    layout: Layout,
    /// What's drawn: `layout` part way through an animation.
    shown: Layout,
    anim: Anim,
    last_frame: Option<f64>,
    size: (f64, f64),
    dpr: f64,
    scroll: (f64, f64),
    hover: Option<Hit>,
    selected: Option<Item>,
    /// Visual mode's fixed end: a task index in the cursor's column.
    anchor: Option<usize>,
    help: bool,
    /// Something to tell the user, until the next thing they do.
    notice: &'static str,
    drag: Option<Drag>,
    pan: Option<(f64, f64)>,
    editing: Option<Edit>,
    ticking: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` on the app, unless a handler already holds it (e.g. the editor's blur fires while we hide it).
fn with_app(f: impl FnOnce(&mut App)) {
    APP.with(|app| {
        if let Ok(mut app) = app.try_borrow_mut() {
            if let Some(app) = app.as_mut() {
                f(app);
            }
        }
    });
}

fn main() {
    console_error_panic_hook::set_once();
    let window = web_sys::window().unwrap();
    let document = window.document().unwrap();
    let element = |id: &str| document.get_element_by_id(id).unwrap();
    let canvas: HtmlCanvasElement = element("board").dyn_into().unwrap();
    let input: HtmlTextAreaElement = element("editor").dyn_into().unwrap();
    let keymap_panel: HtmlElement = element("keymap").dyn_into().unwrap();
    let keymap_text: HtmlTextAreaElement = element("keymap-text").dyn_into().unwrap();
    let keymap_error = element("keymap-error");
    let ctx: CanvasRenderingContext2d = canvas.get_context("2d").unwrap().unwrap().dyn_into().unwrap();
    render::set_baseline(measure_baseline(&document));
    let dark = window.match_media("(prefers-color-scheme: dark)").ok().flatten().is_some_and(|m| m.matches());

    listen(&canvas, "pointerdown", |e: PointerEvent| with_app(|app| app.pointer_down(&e)));
    listen(&canvas, "pointermove", |e: PointerEvent| with_app(|app| app.pointer_move(&e)));
    listen(&canvas, "pointerup", |_: PointerEvent| with_app(|app| app.pointer_up(true)));
    listen(&canvas, "pointercancel", |_: PointerEvent| with_app(|app| app.pointer_up(false)));
    listen(&canvas, "dblclick", |e: MouseEvent| with_app(|app| app.double_click(&e)));
    listen(&canvas, "wheel", |e: WheelEvent| with_app(|app| app.wheel(&e)));
    // Keep focus in the editor when clicking the canvas; pointer_down commits edits itself.
    listen(&canvas, "mousedown", |e: MouseEvent| e.prevent_default());
    listen(&input, "keydown", |e: KeyboardEvent| with_app(|app| app.editor_key(&e)));
    listen(&input, "input", |_: Event| with_app(|app| app.draw()));
    listen(&input, "blur", |_: Event| {
        with_app(|app| {
            app.commit_edit();
            app.close_edit();
            app.draw();
        })
    });
    listen(&keymap_text, "keydown", |e: KeyboardEvent| with_app(|app| app.keymap_key(&e)));
    listen(&window, "keydown", |e: KeyboardEvent| with_app(|app| app.key(&e)));
    listen(&window, "resize", |_: Event| {
        with_app(|app| {
            app.resize();
            app.draw();
        })
    });

    let callback = |f: fn(&mut App)| {
        let closure = Closure::<dyn FnMut()>::new(move || with_app(f));
        let function = closure.as_ref().unchecked_ref::<js_sys::Function>().clone();
        closure.forget();
        function
    };

    let board = load_board().unwrap_or_default();
    let keymap = load_item(KEYMAP_KEY)
        .and_then(|text| keymap::parse(&text).ok())
        .unwrap_or_else(|| keymap::parse(keymap::DEFAULT).unwrap());
    let mut app = App {
        canvas,
        ctx,
        input,
        keymap_panel,
        keymap_text,
        keymap_error,
        tick: callback(App::tick),
        timeout: callback(App::sequence_timeout),
        timeout_id: None,
        theme: if dark { &render::DARK } else { &render::LIGHT },
        history: History::new(board.clone()),
        board,
        keymap,
        typed: Typed::default(),
        clip: None,
        last_change: None,
        search: None,
        highlight: false,
        layout: Layout::default(),
        shown: Layout::default(),
        anim: Anim::default(),
        last_frame: None,
        size: (0.0, 0.0),
        dpr: 1.0,
        scroll: (0.0, 0.0),
        hover: None,
        selected: None,
        anchor: None,
        help: false,
        notice: "",
        drag: None,
        pan: None,
        editing: None,
        ticking: false,
    };
    app.relayout();
    app.shown = app.anim.step(&app.board, &app.layout, f64::INFINITY).0;
    app.resize();
    app.draw();
    APP.with(|a| *a.borrow_mut() = Some(app));
}

impl App {
    fn mode(&self) -> Mode {
        if self.anchor.is_some() {
            Mode::Visual
        } else {
            Mode::Normal
        }
    }

    fn key(&mut self, e: &KeyboardEvent) {
        if self.editing.is_some() {
            return;
        }
        let Some(key) = keymap::event_key(&e.key(), e.ctrl_key(), e.alt_key(), e.meta_key(), e.shift_key()) else {
            return;
        };
        if self.feed(key) {
            e.prevent_default();
        }
        self.draw();
    }

    /// Takes a key, and runs what it completes. Returns whether the key was used.
    fn feed(&mut self, key: String) -> bool {
        self.cancel_timeout();
        loop {
            match self.typed.feed(&self.keymap, self.mode(), &key) {
                Fed::Unused => return false,
                Fed::Used => return true,
                Fed::Wait => {
                    self.timeout_id = web_sys::window()
                        .unwrap()
                        .set_timeout_with_callback_and_timeout_and_arguments_0(&self.timeout, SEQUENCE_TIMEOUT_MS)
                        .ok();
                    return true;
                }
                Fed::Run(action, count) => {
                    self.run(action, count);
                    return true;
                }
                // The keys before this one ran; it starts over.
                Fed::Broke(action, count) => self.run(action, count),
            }
        }
    }

    fn sequence_timeout(&mut self) {
        self.timeout_id = None;
        if let Some((action, count)) = self.typed.timeout(&self.keymap, self.mode()) {
            self.run(action, count);
        }
        self.draw();
    }

    fn cancel_timeout(&mut self) {
        if let Some(id) = self.timeout_id.take() {
            web_sys::window().unwrap().clear_timeout_with_handle(id);
        }
    }

    fn run(&mut self, action: Action, count: Option<usize>) {
        let n = count.unwrap_or(1);
        self.notice = "";
        match action {
            Action::Help => self.help = !self.help,
            Action::Install if !install() => self.notice = "This browser has no install to offer",
            Action::Install => {}
            Action::Export => move_data("exportData"),
            Action::Import => move_data("importData"),
            Action::EditKeymap => self.open_keymap(),
            Action::Undo => (0..n).for_each(|_| self.time_travel(History::undo)),
            Action::Redo => (0..n).for_each(|_| self.time_travel(History::redo)),
            Action::Search => self.start_edit(Edit::Search, Caret::All),
            Action::SearchNext => self.find(true, n),
            Action::SearchPrev => self.find(false, n),
            Action::Repeat => {
                if let Some((action, last_count)) = self.last_change {
                    self.run(action, count.or(last_count));
                }
            }
            // Each press clears one thing: visual mode, then search highlights, then the selection.
            Action::Deselect => {
                if self.anchor.take().is_none() && !std::mem::take(&mut self.highlight) {
                    self.selected = None;
                }
            }
            _ => match self.selected {
                Some(cursor) => self.run_on(cursor, action, count),
                None if self.board.columns.is_empty() => {
                    if matches!(action, Action::NewColumnAfter | Action::NewColumnBefore) {
                        self.start_edit(Edit::NewColumn(0), Caret::All);
                    }
                }
                // With nothing selected, the first key selects the first item.
                None => {
                    if let Some(first) = nav::clamp(&self.board, Item::Task(0, 0)) {
                        self.select(first);
                    }
                }
            },
        }
    }

    /// Runs an action that needs a cursor.
    fn run_on(&mut self, cursor: Item, action: Action, count: Option<usize>) {
        // On a "+ Add" button, editing creates there. Motions, paste and new columns work as usual.
        if nav::is_add(&self.board, cursor) {
            let create = match cursor {
                Item::Task(c, i) => Edit::NewTask(c, i),
                Item::Column(c) => Edit::NewColumn(c),
            };
            match action {
                Action::InsertBelow | Action::InsertAbove | Action::Rename | Action::RenameStart | Action::Change => {
                    return self.start_edit(create, Caret::All);
                }
                Action::NewColumnAfter | Action::NewColumnBefore if matches!(cursor, Item::Column(_)) => {
                    return self.start_edit(create, Caret::All);
                }
                Action::PasteAfter | Action::PasteBefore
                    if matches!((cursor, &self.clip), (Item::Column(_), Some(Clip::Tasks(_)))) =>
                {
                    return;
                }
                Action::Delete | Action::Yank | Action::Visual => return,
                _ if nav::is_move(action) => return,
                _ => {}
            }
        }
        let n = count.unwrap_or(1);
        let c = nav::column(cursor);
        let (above, below) = match cursor {
            Item::Task(_, i) => (i, i + 1),
            Item::Column(_) => (0, 0),
        };
        let repeatable = matches!(action, Action::Delete | Action::PasteAfter | Action::PasteBefore) || nav::is_move(action);
        if repeatable && self.anchor.is_none() {
            self.last_change = Some((action, count));
        }
        match action {
            Action::InsertBelow => self.start_edit(Edit::NewTask(c, below), Caret::All),
            Action::InsertAbove => self.start_edit(Edit::NewTask(c, above), Caret::All),
            Action::NewColumnAfter => self.start_edit(Edit::NewColumn(c + 1), Caret::All),
            Action::NewColumnBefore => self.start_edit(Edit::NewColumn(c), Caret::All),
            Action::Rename => self.start_edit(Edit::Rename(cursor), Caret::End),
            Action::RenameStart => self.start_edit(Edit::Rename(cursor), Caret::Start),
            Action::Change => self.start_edit(Edit::Rename(cursor), Caret::All),
            Action::Visual => {
                self.anchor = match (self.anchor, cursor) {
                    (None, Item::Task(_, i)) => Some(i),
                    _ => None,
                }
            }
            Action::Delete => {
                let target = nav::target(&self.board, cursor, self.anchor, n);
                self.delete(&target);
                self.selected = nav::clamp(&self.board, nav::first(&target));
            }
            Action::Yank => {
                let target = nav::target(&self.board, cursor, self.anchor, n);
                self.clip = Some(self.board.copy(&target));
                self.anchor = None;
                self.select(nav::first(&target));
            }
            Action::PasteAfter | Action::PasteBefore => {
                let Some(clip) = self.clip.clone() else { return };
                // On a "+ Add" button, both paste there.
                let after = action == Action::PasteAfter && !nav::is_add(&self.board, cursor);
                let first = self.board.paste(&clip, cursor, after, n);
                self.anchor = None;
                self.changed();
                self.select(first);
            }
            _ if nav::is_move(action) => {
                let start = nav::target(&self.board, cursor, self.anchor, 1);
                let moved = (0..n).fold(start, |t, _| nav::move_target(&mut self.board, t, action));
                self.changed();
                self.select_moved(cursor, &moved);
            }
            _ => {
                if let Some(next) = nav::motion(&self.board, cursor, action, count) {
                    // Visual mode spans tasks in one column; leaving them ends it.
                    if !matches!(next, Item::Task(nc, _) if nc == c) || nav::is_add(&self.board, next) {
                        self.anchor = None;
                    }
                    self.select(next);
                }
            }
        }
    }

    /// Puts the cursor (and in visual mode, the anchor) back on a moved target.
    fn select_moved(&mut self, cursor: Item, moved: &Target) {
        let Target::Tasks(c, r) = moved else {
            self.select(nav::first(moved));
            return;
        };
        let (last, first) = (r.end - 1, r.start);
        let cursor_at_end = matches!(cursor, Item::Task(_, i) if self.anchor.is_some_and(|a| i >= a));
        if self.anchor.is_some() {
            self.anchor = Some(if cursor_at_end { first } else { last });
        }
        self.select(Item::Task(*c, if cursor_at_end { last } else { first }));
    }

    fn delete(&mut self, target: &Target) {
        self.clip = Some(self.board.cut(target));
        self.anchor = None;
        self.changed();
    }

    fn find(&mut self, forward: bool, n: usize) {
        let Some(query) = self.search.clone() else { return };
        self.highlight = true;
        let mut at = self.selected;
        for _ in 0..n {
            at = nav::search(&self.board, at, &query, forward).or(at);
        }
        self.anchor = None;
        if let Some(item) = at {
            self.select(item);
        }
    }

    fn time_travel(&mut self, step: fn(&mut History<Board>) -> Option<Board>) {
        if let Some(board) = step(&mut self.history) {
            self.board = board;
            self.anchor = None;
            self.persist();
        }
    }

    fn open_keymap(&mut self) {
        self.keymap_text.set_value(&load_item(KEYMAP_KEY).unwrap_or_else(|| keymap::DEFAULT.into()));
        self.keymap_error.set_text_content(None);
        let _ = self.keymap_panel.style().set_property("display", "flex");
        let _ = self.keymap_text.focus();
    }

    fn close_keymap(&mut self) {
        let _ = self.keymap_panel.style().set_property("display", "none");
    }

    fn keymap_key(&mut self, e: &KeyboardEvent) {
        // Typing in the keymap must not trigger board shortcuts.
        e.stop_propagation();
        match e.key().as_str() {
            "Escape" => self.close_keymap(),
            "Enter" if e.ctrl_key() || e.meta_key() => {
                e.prevent_default();
                self.save_keymap();
            }
            _ => {}
        }
    }

    fn save_keymap(&mut self) {
        let text = self.keymap_text.value();
        let custom = !text.trim().is_empty();
        match keymap::parse(if custom { &text } else { keymap::DEFAULT }) {
            Ok(map) => {
                if custom {
                    save_item(KEYMAP_KEY, &text);
                } else if let Some(s) = storage() {
                    let _ = s.remove_item(KEYMAP_KEY);
                }
                self.keymap = map;
                self.close_keymap();
                self.draw();
            }
            Err(err) => self.keymap_error.set_text_content(Some(&err)),
        }
    }

    fn pointer_down(&mut self, e: &PointerEvent) {
        if e.button() != 0 {
            return;
        }
        if self.editing.is_some() {
            // A click while editing just finishes the edit.
            self.commit_edit();
            self.close_edit();
            self.draw();
            return;
        }
        self.anchor = None;
        let screen = screen_point(e);
        match layout::hit(&self.layout, self.to_board(screen)) {
            Some(Hit::Task(c, i)) => self.start_drag(Item::Task(c, i), self.layout.columns[c].tasks[i].rect, e),
            Some(Hit::ColumnHeader(c)) => self.start_drag(Item::Column(c), self.layout.columns[c].rect, e),
            Some(Hit::DeleteTask(c, i)) => self.delete(&Target::Tasks(c, i..i + 1)),
            Some(Hit::DeleteColumn(c)) => self.delete(&Target::Column(c)),
            Some(Hit::AddTask(c)) => self.start_edit(Edit::NewTask(c, self.board.columns[c].tasks.len()), Caret::All),
            Some(Hit::AddColumn) => self.start_edit(Edit::NewColumn(self.board.columns.len()), Caret::All),
            None => {
                self.selected = None;
                self.pan = Some(screen);
                let _ = self.canvas.set_pointer_capture(e.pointer_id());
            }
        }
        self.draw();
    }

    fn start_drag(&mut self, item: Item, r: Rect, e: &PointerEvent) {
        let screen = screen_point(e);
        let p = self.to_board(screen);
        self.selected = Some(item);
        self.drag = Some(Drag { item, grab: (p.0 - r.x, p.1 - r.y), start: screen, pos: screen, active: false });
        let _ = self.canvas.set_pointer_capture(e.pointer_id());
    }

    fn pointer_move(&mut self, e: &PointerEvent) {
        let screen = screen_point(e);
        if let Some(last) = self.pan {
            self.scroll.0 -= screen.0 - last.0;
            self.scroll.1 -= screen.1 - last.1;
            self.pan = Some(screen);
            self.clamp_scroll();
        } else if let Some(d) = &mut self.drag {
            d.pos = screen;
            d.active |= (screen.0 - d.start.0).hypot(screen.1 - d.start.1) > DRAG_THRESHOLD;
            if d.active {
                self.schedule_tick();
            }
        } else {
            self.hover = layout::hit(&self.layout, self.to_board(screen));
        }
        self.draw();
    }

    fn pointer_up(&mut self, drop: bool) {
        let target = if drop { self.drop_target() } else { None };
        // Let the dropped item settle from where it was let go.
        match self.dragged() {
            Some(Dragged { item: Item::Task(c, i), at }) => self.anim.place_task(self.board.columns[c].tasks[i].id, at),
            Some(Dragged { item: Item::Column(c), at }) => self.anim.place_column(self.board.columns[c].id, at),
            None => {}
        }
        let moved = match (self.drag.take().map(|d| d.item), target) {
            (Some(Item::Task(c, i)), Some(Item::Task(tc, ti))) => Some(Item::Task(tc, self.board.move_task((c, i), (tc, ti)))),
            (Some(Item::Column(c)), Some(Item::Column(to))) => Some(Item::Column(self.board.move_column(c, to))),
            _ => None,
        };
        if let Some(item) = moved {
            self.changed();
            self.selected = Some(item);
        }
        self.pan = None;
        self.draw();
    }

    /// Runs a frame of animation and auto-scroll. Re-schedules itself until both stop.
    fn tick(&mut self) {
        self.ticking = false;
        let now = js_sys::Date::now();
        let dt = self.last_frame.map_or(16.0, |last| now - last);
        let (shown, moving) = self.anim.step(&self.board, &self.layout, dt);
        self.shown = shown;
        let scrolled = self.auto_scroll();
        self.draw();
        self.last_frame = (moving || scrolled).then_some(now);
        if self.last_frame.is_some() {
            self.schedule_tick();
        }
    }

    /// Scrolls while a drag is held near a viewport edge. Returns whether it scrolled.
    fn auto_scroll(&mut self) -> bool {
        let Some(d) = self.drag.as_ref().filter(|d| d.active) else { return false };
        let before = self.scroll;
        self.scroll.0 += edge_speed(d.pos.0, self.size.0);
        self.scroll.1 += edge_speed(d.pos.1, self.size.1);
        self.clamp_scroll();
        self.scroll != before
    }

    fn schedule_tick(&mut self) {
        if !self.ticking {
            self.ticking = web_sys::window().unwrap().request_animation_frame(&self.tick).is_ok();
        }
    }

    fn double_click(&mut self, e: &MouseEvent) {
        match layout::hit(&self.layout, self.to_board(screen_point(e))) {
            Some(Hit::Task(c, i)) => self.start_edit(Edit::Rename(Item::Task(c, i)), Caret::All),
            Some(Hit::ColumnHeader(c)) => self.start_edit(Edit::Rename(Item::Column(c)), Caret::All),
            _ => return,
        }
        self.draw();
    }

    fn wheel(&mut self, e: &WheelEvent) {
        e.prevent_default();
        let (dx, dy) = if e.shift_key() { (e.delta_y(), 0.0) } else { (e.delta_x(), e.delta_y()) };
        self.scroll.0 += dx;
        self.scroll.1 += dy;
        self.clamp_scroll();
        self.draw();
    }

    fn editor_key(&mut self, e: &KeyboardEvent) {
        // Typing in the editor must not trigger board shortcuts.
        e.stop_propagation();
        if e.is_composing() {
            return;
        }
        match e.key().as_str() {
            "Enter" => {
                e.prevent_default();
                self.commit_edit();
                self.close_edit();
            }
            // Like vim, Esc keeps what you typed. Only a search is cancelled, as on vim's command line.
            "Escape" => {
                if self.editing != Some(Edit::Search) {
                    self.commit_edit();
                }
                self.close_edit();
            }
            _ => return,
        }
        self.draw();
    }

    fn start_edit(&mut self, edit: Edit, caret: Caret) {
        let (value, placeholder) = match edit {
            Edit::NewColumn(_) => (String::new(), "Column name"),
            Edit::NewTask(..) => (String::new(), "Task title"),
            Edit::Search => (String::new(), "Search"),
            Edit::Rename(Item::Column(c)) => (self.board.columns[c].title.clone(), ""),
            Edit::Rename(Item::Task(c, i)) => (self.board.columns[c].tasks[i].title.clone(), ""),
        };
        self.anchor = None;
        self.editing = Some(edit);
        self.input.set_value(&value);
        self.input.set_placeholder(placeholder);
        let bold = matches!(edit, Edit::NewColumn(_) | Edit::Rename(Item::Column(_)));
        let _ = self.input.style().set_property("font-weight", if bold { "600" } else { "normal" });
        let _ = self.input.style().set_property("display", "block");
        self.relayout();
        self.reveal_gap();
        self.position_editor();
        let _ = self.input.focus();
        let end = value.encode_utf16().count() as u32;
        match caret {
            Caret::All => self.input.select(),
            Caret::Start => {
                let _ = self.input.set_selection_range(0, 0);
            }
            Caret::End => {
                let _ = self.input.set_selection_range(end, end);
            }
        }
    }

    fn commit_edit(&mut self) {
        let Some(edit) = self.editing else { return };
        let text = self.input.value().replace('\n', " ").trim().to_string();
        if text.is_empty() {
            return;
        }
        let item = match edit {
            Edit::Search => {
                self.search = Some(text);
                self.find(true, 1);
                return;
            }
            Edit::NewColumn(at) => {
                self.board.insert_column(at, text);
                Item::Column(at)
            }
            Edit::NewTask(c, at) => {
                self.board.insert_task(c, at, text);
                Item::Task(c, at)
            }
            Edit::Rename(item) => {
                self.board.rename(item, text);
                item
            }
        };
        self.changed();
        self.select(item);
    }

    fn close_edit(&mut self) {
        self.editing = None;
        let _ = self.input.style().set_property("display", "none");
        self.relayout();
    }

    fn select(&mut self, item: Item) {
        self.selected = Some(item);
        self.reveal(layout::item_rect(&self.layout, item));
    }

    fn reveal_gap(&mut self) {
        if let Some(r) = self.layout.gap {
            self.reveal(r);
        }
    }

    /// Scrolls just enough to bring `r` into view.
    fn reveal(&mut self, r: Rect) {
        self.scroll.0 = scroll_to_fit(self.scroll.0, self.size.0, r.x, r.w);
        self.scroll.1 = scroll_to_fit(self.scroll.1, self.size.1, r.y, r.h);
        self.clamp_scroll();
    }

    /// Call after every board edit.
    fn changed(&mut self) {
        self.history.record(&self.board);
        self.persist();
    }

    fn persist(&mut self) {
        if let Ok(json) = serde_json::to_string(&self.board) {
            save_item(BOARD_KEY, &json);
        }
        self.relayout();
        self.selected = self.selected.and_then(|s| nav::clamp(&self.board, s));
    }

    fn relayout(&mut self) {
        let gap = match self.editing {
            Some(Edit::NewTask(c, i)) => Some(Item::Task(c, i)),
            Some(Edit::NewColumn(i)) => Some(Item::Column(i)),
            _ => None,
        };
        let ctx = &self.ctx;
        let measure = |font: &str, text: &str| {
            ctx.set_font(font);
            ctx.measure_text(text).map_or(0.0, |m| m.width())
        };
        self.layout = layout::layout(&self.board, gap, &measure);
        self.clamp_scroll();
        self.schedule_tick();
    }

    fn resize(&mut self) {
        self.dpr = web_sys::window().unwrap().device_pixel_ratio();
        self.size = (self.canvas.client_width() as f64, self.canvas.client_height() as f64);
        self.canvas.set_width((self.size.0 * self.dpr).round() as u32);
        self.canvas.set_height((self.size.1 * self.dpr).round() as u32);
        self.clamp_scroll();
    }

    fn clamp_scroll(&mut self) {
        let max_x = (self.layout.width - self.size.0).max(0.0);
        let max_y = (self.layout.height - self.size.1).max(0.0);
        self.scroll = (self.scroll.0.clamp(0.0, max_x), self.scroll.1.clamp(0.0, max_y));
    }

    fn dragged(&self) -> Option<Dragged> {
        self.drag.as_ref().filter(|d| d.active).map(|d| Dragged {
            item: d.item,
            at: (d.pos.0 - d.grab.0 + self.scroll.0, d.pos.1 - d.grab.1 + self.scroll.1),
        })
    }

    fn draw(&self) {
        let visual = match (self.selected, self.anchor) {
            (Some(cursor), Some(_)) => match nav::target(&self.board, cursor, self.anchor, 1) {
                Target::Tasks(c, r) => Some((c, r)),
                Target::Column(_) => None,
            },
            _ => None,
        };
        let status = format!(
            "{}{}{}",
            if visual.is_some() { "-- VISUAL --  " } else { "" },
            self.typed.shown(),
            self.notice,
        );
        let help = self.help.then(|| self.keymap.help(self.mode(), keymap::ACTIONS));
        // While typing a search, highlight what it would find, like vim's incsearch.
        let query = match self.editing {
            Some(Edit::Search) => Some(self.input.value()),
            _ => self.search.clone().filter(|_| self.highlight),
        };
        // While editing, the editor is the only selection on screen.
        let scene = Scene {
            layout: &self.shown,
            theme: self.theme,
            size: self.size,
            dpr: self.dpr,
            scroll: self.scroll,
            hover: self.hover,
            selected: self.selected.filter(|_| self.editing.is_none()),
            visual,
            dragged: self.dragged(),
            drop: self.drop_target(),
            ghosts: &self.anim.ghosts,
            query: query.as_deref(),
            help: help.as_deref(),
            status: &status,
        };
        render::draw(&self.ctx, &scene);
        let _ = self.canvas.style().set_property("cursor", self.cursor());
        self.position_editor();
    }

    fn cursor(&self) -> &'static str {
        if self.pan.is_some() || self.drag.as_ref().is_some_and(|d| d.active) {
            return "grabbing";
        }
        match self.hover {
            Some(Hit::Task(..) | Hit::ColumnHeader(_)) => "grab",
            Some(Hit::DeleteTask(..) | Hit::DeleteColumn(_) | Hit::AddTask(_) | Hit::AddColumn) => "pointer",
            None => "default",
        }
    }

    fn position_editor(&self) {
        let Some(edit) = self.editing else { return };
        let r = match edit {
            Edit::NewColumn(_) | Edit::NewTask(..) => self.layout.gap.unwrap_or_default(),
            Edit::Rename(item) => layout::item_rect(&self.layout, item),
            // A command line at the bottom-left, like vim's.
            Edit::Search => Rect { x: self.scroll.0 + GAP, y: self.scroll.1 + self.size.1 - ROW_H - GAP, w: 320.0, h: ROW_H },
        };
        let style = self.input.style();
        for (prop, v) in [("left", r.x - self.scroll.0), ("top", r.y - self.scroll.1), ("width", r.w), ("height", r.h)] {
            let _ = style.set_property(prop, &format!("{v}px"));
        }
        // Grow to fit what's typed. scroll_height leaves out the 2px borders.
        let fit = r.h.max(self.input.scroll_height() as f64 + 4.0);
        let _ = style.set_property("height", &format!("{fit}px"));
    }

    fn drop_target(&self) -> Option<Item> {
        let d = self.drag.as_ref().filter(|d| d.active)?;
        let p = self.to_board(d.pos);
        match d.item {
            Item::Task(..) => layout::task_drop_target(&self.layout, p),
            Item::Column(_) => Some(layout::column_drop_target(&self.layout, p.0)),
        }
    }

    fn to_board(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (x + self.scroll.0, y + self.scroll.1)
    }
}

/// Auto-scroll speed in px per frame for a pointer at `pos` in a viewport of `size` (one axis).
fn edge_speed(pos: f64, size: f64) -> f64 {
    const ZONE: f64 = 48.0;
    const MAX: f64 = 16.0;
    if pos < ZONE {
        -MAX * ((ZONE - pos) / ZONE).min(1.0)
    } else if pos > size - ZONE {
        MAX * ((pos - (size - ZONE)) / ZONE).min(1.0)
    } else {
        0.0
    }
}

/// The smallest scroll change (one axis) that brings `start..start + len` into view, with a margin.
fn scroll_to_fit(scroll: f64, view: f64, start: f64, len: f64) -> f64 {
    if start - GAP < scroll {
        start - GAP
    } else if start + len + GAP > scroll + view {
        start + len + GAP - view
    } else {
        scroll
    }
}

fn screen_point(e: &MouseEvent) -> (f64, f64) {
    (e.client_x() as f64, e.client_y() as f64)
}

fn listen<E: JsCast + 'static>(target: &EventTarget, name: &str, mut f: impl FnMut(E) + 'static) {
    let cb = Closure::<dyn FnMut(Event)>::new(move |e: Event| f(e.unchecked_into()));
    target.add_event_listener_with_callback(name, cb.as_ref().unchecked_ref()).unwrap();
    cb.forget();
}

/// Where the browser puts the text baseline in a `LINE_H`-tall line of the board's font.
/// An empty inline-block's bottom sits on the baseline.
fn measure_baseline(document: &web_sys::Document) -> f64 {
    let line = document.create_element("div").unwrap();
    let _ = line.set_attribute("style", &format!("position: fixed; visibility: hidden; font: {FONT}; line-height: {LINE_H}px"));
    line.set_inner_html("<span style=\"display: inline-block\"></span>x");
    let body = document.body().unwrap();
    let _ = body.append_child(&line);
    let marker = line.first_element_child().unwrap();
    let baseline = marker.get_bounding_client_rect().bottom() - line.get_bounding_client_rect().top();
    line.remove();
    baseline
}

/// Asks the page's data.js to save the board and keymap to a file (`exportData`), or to load them back from
/// one (`importData`).
fn move_data(ask: &str) {
    let window: JsValue = web_sys::window().unwrap().into();
    if let Ok(ask) = js_sys::Reflect::get(&window, &ask.into()).and_then(|ask| ask.dyn_into::<js_sys::Function>()) {
        let _ = ask.call1(&window, &"kanban".into());
    }
}

/// Shows the browser's offer to install the app, which the page keeps when the browser makes one. False when
/// there's none to show: the browser makes none, or the app is installed already.
fn install() -> bool {
    let window: JsValue = web_sys::window().unwrap().into();
    let name = JsValue::from_str("installPrompt");
    let Ok(offer) = js_sys::Reflect::get(&window, &name) else { return false };
    let Ok(show) = js_sys::Reflect::get(&offer, &"prompt".into()).and_then(|show| show.dyn_into::<js_sys::Function>()) else { return false };
    // An offer can be shown once.
    let _ = js_sys::Reflect::set(&window, &name, &JsValue::UNDEFINED);
    show.call0(&offer).is_ok()
}

fn storage() -> Option<Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

fn load_item(key: &str) -> Option<String> {
    storage()?.get_item(key).ok()?
}

fn save_item(key: &str, value: &str) {
    if let Some(s) = storage() {
        let _ = s.set_item(key, value);
    }
}

fn load_board() -> Option<Board> {
    serde_json::from_str(&load_item(BOARD_KEY)?).ok()
}
