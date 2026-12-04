//! Imperative shell: keys and Jira's answers in, edits and canvas draws out.
//! Edits apply locally at once. Only `:w` writes to Jira, and it shows you the plan first.

mod adf;
mod api;
mod commands;
mod jira;
mod keymap;
mod menu;
mod model;
mod rc;
mod render;
mod ui;
mod view;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use vimkeys::{Fed, History, Typed};
use modeline::anim::Anim;
use modeline::jumps::Jumps;
use modeline::page::{self, Asking};
use modeline::draw::Live;
use modeline::rows::{center, find, reveal, search, Cursor, Motion};
use modeline::tabs::{Strip, Tabs};
use modeline::web::{listen, load_item, measure_baseline, move_data, open_url, save_item};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;
use web_sys::{CanvasRenderingContext2d, Event, HtmlCanvasElement, HtmlElement, HtmlImageElement, KeyboardEvent, MouseEvent, WheelEvent};

use commands::{Action, Scope, Takes};
use keymap::{Keymap, Mode};
use model::{Board, Change, Detail, Edits, Group, Grouping, Issue, NewIssue, Op, Person, Rich, Sprint, Stands};
use render::{Frame, OpState, Theme};
use modeline::plan::Step;
use view::{Column, Field, Heading, IssueRow, Laid, ListRow, Rows, ITEM_H, LINE_H};

const RC_KEY: &str = "jira.rc";
const EDITS_KEY: &str = "jira.edits";
const BOARD_KEY: &str = "jira.board";
const FOLDS_KEY: &str = "jira.folds";
const TAB_KEY: &str = "jira.tab";
/// How long picked-up issues take to shrink into the pill that follows the mouse.
const SHRINK_MS: f64 = 180.0;
/// What's in `loading` while the views are being searched.
const VIEWS: &str = "views";
/// How tall the header above the canvas is.
const HEADER_H: f64 = 44.0;
/// How long a status message stays up.
const MESSAGE_MS: i32 = 3000;
/// How long to wait for the next key when a sequence is also a prefix of a longer one (vim's timeoutlen).
const SEQUENCE_TIMEOUT_MS: i32 = 1000;
/// Room left at the bottom for the status line.
const STATUS_H: f64 = 44.0;
/// What naming a view says when the name can't be written in a config.
const QUOTED: &str = "A view's name can't have a \" in it";
/// What deleting says when there's nothing to delete.
const NOT_A_DRAFT: &str = "Only a comment or an issue you haven't written yet can be deleted";
/// What changing a written issue's summary, type or description says.
const WRITTEN: &str = "Only an issue you haven't written yet can be changed that way";

/// The bindings that vim keys, or `standard` ones, come with. On a Mac, standard keys use Cmd where others use
/// Ctrl.
fn default_keymap(standard: bool) -> String {
    let mac = web_sys::window().and_then(|w| w.navigator().platform().ok()).is_some_and(|p| p.starts_with("Mac"));
    if standard && mac { keymap::STANDARD.replace("<C-", "<D-") } else if standard { keymap::STANDARD.into() } else { keymap::DEFAULT.into() }
}

/// Reads a config, and the keymap it makes: its bindings on top of the ones its keys come with.
fn read_rc(text: &str) -> Result<(rc::Rc, (Keymap, Keymap)), String> {
    let rc = rc::parse(text, keymap::check)?;
    let keymap = keymap::parse(&format!("{}\n{}", default_keymap(rc.standard), rc.maps.join("\n")))?;
    Ok((rc, keymap))
}

/// Something saved in this browser, or its default.
fn saved<T: serde::de::DeserializeOwned + Default>(key: &str) -> T {
    load_item(key).and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default()
}

fn save<T: serde::Serialize>(key: &str, value: &T) {
    if let Ok(json) = serde_json::to_string(value) {
        save_item(key, &json);
    }
}

#[derive(Clone, PartialEq)]
enum Screen {
    /// The views, as a list or a board.
    Main,
    Issue(String),
}

/// Where you are in an open issue, and what you've folded and opened there.
#[derive(Default)]
struct IssueView {
    at: Cursor,
    folds: BTreeSet<IssueRow>,
    details: BTreeSet<(usize, usize)>,
}

/// Where you are in a view: its list's cursor, and its board's cursor and scroll.
#[derive(Default)]
struct TabAt {
    list: Cursor,
    card: (usize, usize),
    scroll: (f64, f64),
}

/// Issues picked up with the mouse on the main screen, to drop on another group.
struct Carry {
    keys: Vec<String>,
    /// What's carried: the list's rows, or the board's cards.
    rows: Vec<usize>,
    cards: Vec<(usize, usize)>,
    /// Where the row or card pressed sat on screen: x, y, width, height.
    from: [f64; 4],
    /// Where the mouse went down, and where it is now.
    down: (f64, f64),
    now: (f64, f64),
    /// When it began to move, once it had moved far enough to mean it.
    since: Option<f64>,
    label: String,
}

/// A row whose text can go round while the cursor or the mouse is on it: a row of the list, a card of the
/// board by its column and place, a row of an open issue, or a tab.
#[derive(Clone, Copy, Debug, PartialEq)]
enum LiveRow {
    List(usize),
    Card(usize, usize),
    Issue(usize),
    Tab(usize),
}

/// What undo and redo step through: your edits, and your config, where the views are.
type Undoable = (Edits, String);

/// What a click in an open issue lands on.
enum Hit {
    /// A heading's fold arrow: one click folds or unfolds it.
    Arrow(usize),
    /// A <details> summary: a click opens or closes it.
    Details(usize),
    Link(usize, String),
    /// Anything else: a click selects it, a drag selects rows.
    Row(usize),
}

/// What the panel in the middle of the screen is editing.
enum Editing {
    Config,
    /// A comment on these issues: a new one, or the draft it takes the place of.
    Comment { keys: Vec<String>, replaces: Option<usize> },
    /// Rich text of the issue `key`, written as markdown. `kept` are the nodes its `adf:` links stand for.
    Rich { key: String, what: RichOf, kept: Vec<serde_json::Value> },
}

/// Which of an issue's rich texts: its description, a comment of yours by its id, or a field by its id.
#[derive(Clone, Debug, PartialEq)]
enum RichOf {
    Description,
    Comment(String),
    Field(String),
}

/// What editing something of an issue says while Jira hasn't yet said what can be edited.
const LOADING: &str = "Still loading the issue. Try again in a moment";

/// The `:w` plan and how each call is going.
type Plan = modeline::plan::Plan<Op>;

struct App {
    canvas: HtmlCanvasElement,
    ctx: CanvasRenderingContext2d,
    /// Measures markdown text, on a canvas of its own.
    measurer: render::Measurer,
    cmd: page::CommandLine,
    /// What Tab would fill in, shown after what's typed.
    /// What matches what's typed, above the command line.
    /// The right-click menu, and what each of its items does.
    menu: page::Menu<(Action, &'static str)>,
    /// What Tab cycles through: the matches for what was typed, with what each is, and which one is filled in.
    /// The people Jira found for a word typed after :assign, and that word.
    people: (String, Vec<Person>),
    /// The panel that edits the config or a comment, and which.
    panel: page::Panel,
    editing: Editing,
    /// Timer callback that runs `App::sequence_timeout`.
    timeout: js_sys::Function,
    timeout_id: Option<i32>,
    /// The colours everything is drawn in, and what they come from: the theme's name, and the colours set
    /// on top of it.
    theme: Theme,
    theme_name: String,
    colors: Vec<(String, String)>,
    char_w: f64,
    size: (f64, f64),
    dpr: f64,
    /// How much bigger than usual everything is drawn, from the config's font size.
    scale: f64,
    /// Your config, as text, and what it says.
    rc: String,
    views: Vec<rc::View>,
    /// The view whose tab is showing, its groups, and where you were in the other views.
    tab: usize,
    groups: Vec<Group>,
    tabs_at: HashMap<String, TabAt>,
    /// Each tab's title and count, and the strip they're on.
    tab_labels: Vec<(String, usize)>,
    strip: Tabs,
    /// The rows that are live, where text too long for its room goes round: the cursor's and the one under
    /// the mouse, which is kept here too. And the live tabs, as the strip's drawing wants them.
    live: Live<LiveRow>,
    mouse_on: Option<LiveRow>,
    tab_live: Vec<(usize, f64)>,
    /// Whether the cursor is on the strip of tabs, not in the view under it.
    on_strip: bool,
    standard: bool,
    proxy: String,
    /// What keys do on the main screen, and in an issue.
    keymap: (Keymap, Keymap),
    /// Whether the command line is listing keys, for `?`, or taking a search.
    /// The last search, and whether to highlight its matches, like vim's hlsearch.
    search: Option<String>,
    highlight: bool,
    /// The keys typed so far of an unfinished sequence, and the count typed before it.
    typed: Typed,
    board: Board,
    /// Each open issue's description, comments and where it can move, once fetched.
    details: HashMap<String, Detail>,
    /// What's being fetched: `VIEWS`, or issue keys.
    loading: BTreeSet<String>,
    /// Issues fetched before the last refresh, to fetch again when they're next shown.
    stale: BTreeSet<String>,
    /// Why the last refresh failed, if it did.
    failed: Option<String>,
    /// What the showing view lists: the issues you've made in it and not written yet, then what its JQL found.
    listed: Vec<String>,
    /// The project new issues go in when their view doesn't say, and the type they're made as.
    project: String,
    issue_type: String,
    /// The types of issue each project takes, by project key, once Jira has said.
    types: HashMap<String, Vec<String>>,
    /// The group a new issue was asked for in with the mouse: a column's button or menu. Without one it goes
    /// in the cursor's group.
    new_in: Option<Group>,
    /// The column whose button for a new issue the mouse is over.
    hover_new: Option<usize>,
    /// The keys Jira gave the issues this write has made, by the keys they had here.
    made: HashMap<String, String>,
    /// How many calls of a write have worked. What was asked of Jira before the latest one is out of date.
    writes: u32,
    /// Whether to refresh again once the refresh that's running ends: it asked with views, or before a
    /// write, that have changed since.
    refresh_again: bool,
    edits: Edits,
    history: History<Undoable>,
    /// What narrows the main screen for now.
    filter: String,
    /// Every issue as it will be once your edits are written.
    shown: BTreeMap<String, Issue>,
    screen: Screen,
    list_at: Cursor,
    list_rows: Rows<ListRow>,
    list_titles: Vec<Heading>,
    /// The headings folded away in the list.
    list_folds: BTreeSet<String>,
    list_anim: Anim<ListRow>,
    /// The board's columns, the column and card the cursor is on, and how far it's scrolled.
    columns: Vec<Column>,
    board_at: (usize, usize),
    board_scroll: (f64, f64),
    /// The other end of the board's selection: a card of the cursor's column.
    board_anchor: Option<usize>,
    issue_views: HashMap<String, IssueView>,
    /// The open issue, laid out.
    laid: Laid,
    issue_anim: Anim<IssueRow>,
    /// Places big moves left from: screen and row.
    jumps: Jumps<(Screen, usize)>,
    plan: Option<Plan>,
    message: String,
    /// The message the clear timer was started for, so a new message restarts it.
    timed_message: String,
    message_timer: Option<i32>,
    /// Timer callback that clears the message.
    clear_message: js_sys::Function,
    /// Runs `frame`, from requestAnimationFrame.
    tick: js_sys::Function,
    ticking: bool,
    /// When the last frame ran, while animating.
    last_frame: Option<f64>,
    /// Jump straight to the layout next frame, e.g. after switching screens.
    snap: bool,
    /// In an issue, the row a mouse drag started on, while the button is down. On the main screen, the
    /// issues the mouse picked up.
    drag: Option<usize>,
    carry: Option<Carry>,
    /// Whether nothing is selected: no cursor shows until a key or a click puts it somewhere.
    no_cursor: bool,
    /// The hint the canvas shows for what's under the mouse.
    hint: String,
    /// The row whose fold arrow the mouse is over, and what else under it a click would act on.
    hover_arrow: Option<usize>,
    hover: Option<(usize, [f64; 4])>,
    /// What the mouse last pressed, and whether that press was the second of a double click, which opens what
    /// it's on once the button is let go.
    pressed: Option<usize>,
    opening: bool,
    /// The header above the canvas, with what it shows now, and the plan's buttons.
    header: page::Header,
    /// Profile pictures by URL, loaded once each.
    images: HashMap<String, HtmlImageElement>,
    /// Image onload callback that redraws.
    redraw: js_sys::Function,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` on the app, unless a handler already holds it (e.g. the command line's blur fires while we hide it).
fn with_app(f: impl FnOnce(&mut App)) {
    APP.with(|app| {
        if let Ok(mut app) = app.try_borrow_mut() {
            if let Some(app) = app.as_mut() {
                f(app);
                app.time_message();
            }
        }
    });
}

/// A callback for the browser to call later, kept for as long as the page is.
fn callback(f: impl FnMut() + 'static) -> js_sys::Function {
    let closure = Closure::<dyn FnMut()>::new(f);
    let function = closure.as_ref().unchecked_ref::<js_sys::Function>().clone();
    closure.forget();
    function
}

fn main() {
    console_error_panic_hook::set_once();
    let window = web_sys::window().unwrap();
    let document = window.document().unwrap();
    page::mount(&document, include_str!("../mark.svg"));
    let element = |id: &str| document.get_element_by_id(id).unwrap();
    let canvas: HtmlCanvasElement = element("view").dyn_into().unwrap();
    let cmd = page::CommandLine::new(&document);
    let menu: HtmlElement = element("menu").dyn_into().unwrap();
    let header = page::Header::new(&document);
    let panel = page::Panel::new(&document);
    let ctx: CanvasRenderingContext2d = canvas.get_context("2d").unwrap().unwrap().dyn_into().unwrap();
    let measuring: HtmlCanvasElement = document.create_element("canvas").unwrap().dyn_into().unwrap();
    let measurer = render::Measurer::new(measuring.get_context("2d").unwrap().unwrap().dyn_into().unwrap());

    listen(&canvas, "mousedown", |e: MouseEvent| with_app(|app| app.click(&e)));
    listen(&header.bar, "mousedown", |e: MouseEvent| with_app(|app| app.press_button(&e)));
    listen(&element("keymap-foot"), "click", |e: MouseEvent| with_app(|app| app.ask_panel(page::Panel::button(&e))));
    listen(&header.plan_buttons, "mousedown", |e: MouseEvent| with_app(|app| app.press_button(&e)));
    listen(&canvas, "contextmenu", |e: MouseEvent| with_app(|app| app.open_menu(&e)));
    listen(&menu, "mousedown", |e: MouseEvent| with_app(|app| app.pick_menu(&e)));
    listen(&menu, "contextmenu", |e: MouseEvent| e.prevent_default());
    listen(&canvas, "mousemove", |e: MouseEvent| with_app(|app| app.mouse_move(&e)));
    // Text going round under the mouse stops once the mouse is off the page.
    listen(&canvas, "mouseleave", |_: MouseEvent| {
        with_app(|app| {
            app.mouse_on = None;
            app.draw();
        })
    });
    listen(&window, "mouseup", |_: MouseEvent| with_app(|app| app.mouse_up()));
    listen(&canvas, "wheel", |e: WheelEvent| with_app(|app| app.wheel(&e)));
    listen(&window, "popstate", |_: Event| with_app(|app| app.follow_url()));
    listen(&cmd.input, "keydown", |e: KeyboardEvent| with_app(|app| app.cmd_key(&e)));
    listen(&cmd.input, "input", |_: Event| {
        with_app(|app| {
            if app.cmd.searching() {
                // Matches light up as you type, like vim's incsearch.
                return app.draw();
            }
            app.cmd.completing = None;
            app.show_matches();
            app.look_up_people();
        })
    });
    listen(&cmd.input, "blur", |_: Event| with_app(|app| app.close_cmd()));
    listen(&cmd.list, "mousedown", |e: MouseEvent| with_app(|app| app.pick_match(&e)));
    listen(&panel.text, "keydown", |e: KeyboardEvent| with_app(|app| app.ask_panel(page::Panel::key(&e))));
    listen(&panel.text, "input", |_: Event| with_app(|app| app.paint_panel()));
    listen(&panel.text, "scroll", |_: Event| with_app(|app| app.panel.scroll()));
    listen(&window, "keydown", |e: KeyboardEvent| with_app(|app| app.key(&e)));
    listen(&window, "resize", |_: Event| {
        with_app(|app| {
            app.resize();
            app.draw();
        })
    });

    let text = load_item(RC_KEY).unwrap_or(rc::DEFAULT.to_string());
    // A config that no longer reads gives way to the usual one, and stays saved to be fixed.
    let (config, keymap) = read_rc(&text).unwrap_or_else(|_| read_rc(rc::DEFAULT).unwrap());
    let edits: Edits = saved(EDITS_KEY);
    let mut app = App {
        canvas,
        ctx,
        measurer,
        cmd,
        menu: page::Menu::new(menu.clone()),
        people: (String::new(), Vec::new()),
        panel,
        editing: Editing::Config,
        timeout: callback(|| with_app(App::sequence_timeout)),
        timeout_id: None,
        theme: render::LIGHT,
        theme_name: config.theme.clone(),
        colors: config.colors.clone(),
        char_w: 7.2,
        size: (0.0, 0.0),
        dpr: 1.0,
        scale: 1.0,
        rc: text.clone(),
        views: Vec::new(),
        tab: 0,
        groups: Vec::new(),
        tabs_at: HashMap::new(),
        tab_labels: Vec::new(),
        strip: Tabs::default(),
        live: Live::default(),
        mouse_on: None,
        tab_live: Vec::new(),
        on_strip: false,
        standard: config.standard,
        proxy: String::new(),
        keymap: keymap::parse(keymap::DEFAULT).unwrap(),
        search: None,
        highlight: false,
        typed: Typed::default(),
        board: saved(BOARD_KEY),
        details: HashMap::new(),
        loading: BTreeSet::new(),
        stale: BTreeSet::new(),
        failed: None,
        listed: Vec::new(),
        project: String::new(),
        issue_type: String::new(),
        types: HashMap::new(),
        new_in: None,
        hover_new: None,
        made: HashMap::new(),
        writes: 0,
        refresh_again: false,
        history: History::new((edits.clone(), text)),
        edits,
        filter: String::new(),
        shown: BTreeMap::new(),
        screen: Screen::Main,
        list_at: Cursor::default(),
        list_rows: Rows::default(),
        list_titles: Vec::new(),
        list_folds: saved(FOLDS_KEY),
        list_anim: Anim::default(),
        columns: Vec::new(),
        board_at: (0, 0),
        board_scroll: (0.0, 0.0),
        board_anchor: None,
        issue_views: HashMap::new(),
        laid: Laid::default(),
        issue_anim: Anim::default(),
        jumps: Jumps::default(),
        plan: None,
        message: String::new(),
        timed_message: String::new(),
        message_timer: None,
        clear_message: callback(|| {
            with_app(|app| {
                app.message.clear();
                app.draw();
            })
        }),
        tick: callback(|| with_app(App::frame)),
        ticking: false,
        last_frame: None,
        snap: true,
        drag: None,
        carry: None,
        // With standard keys, nothing is selected until you pick something.
        no_cursor: config.standard,
        hint: String::new(),
        hover_arrow: None,
        hover: None,
        pressed: None,
        opening: false,
        header,
        images: HashMap::new(),
        redraw: callback(|| with_app(App::draw)),
    };
    // Shows what was here last time at once, then asks Jira again.
    app.apply((config, keymap), false);
    let last = load_item(TAB_KEY);
    app.tab = app.views.iter().position(|view| Some(&view.title) == last.as_ref()).unwrap_or(0);
    app.relayout();
    app.draw();
    APP.with(|a| *a.borrow_mut() = Some(app));
    with_app(App::refresh_all);
    with_app(App::retheme);
    // A theme that follows the system changes with it.
    modeline::web::on_scheme_change(|_| {
        with_app(|app| {
            app.retheme();
            app.draw();
        })
    });
    with_app(App::follow_url);
}

/// The issue the page's URL names after its #.
fn url_issue() -> Option<String> {
    let hash = web_sys::window()?.location().hash().ok()?;
    // An issue that isn't written yet is named by the key it has here.
    let unwritten = hash.strip_prefix("#+").filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).map(|n| format!("+{n}"));
    unwritten.or_else(|| model::parse_key(&hash))
}

/// The motion an action is, if it's one every screen of rows has.
fn motion_of(action: Action) -> Option<Motion> {
    Some(match action {
        Action::Down => Motion::Down,
        Action::Up => Motion::Up,
        Action::Top => Motion::Top,
        Action::Bottom => Motion::Bottom,
        Action::HalfDown => Motion::HalfDown,
        Action::HalfUp => Motion::HalfUp,
        Action::PageDown => Motion::PageDown,
        Action::PageUp => Motion::PageUp,
        _ => return None,
    })
}

impl App {
    fn scope(&self) -> Scope {
        if self.screen == Screen::Main { Scope::Main } else { Scope::Issue }
    }

    fn keys(&self) -> &Keymap {
        if self.screen == Screen::Main { &self.keymap.0 } else { &self.keymap.1 }
    }

    /// The view whose tab is showing.
    fn view(&self) -> Option<&rc::View> {
        self.views.get(self.tab)
    }

    /// What the showing view's JQL found, in Jira's order.
    fn found(&self) -> &[String] {
        &self.listed
    }

    /// The issue `key` as Jira has it, or for one that isn't written yet, as Jira will first make it.
    fn has(&self, key: &str) -> Option<Issue> {
        let unwritten = || self.edits.get(key)?.new.as_ref().map(|new| model::fresh(key, new, self.start(&new.project)));
        self.board.issues.get(key).cloned().or_else(unwritten)
    }

    /// The status a new issue of `project` starts in, as far as is known: the first to-do status of the
    /// project's workflow, or of any seen.
    fn start(&self, project: &str) -> (&str, model::Category) {
        let todo = |status: &&String| self.board.statuses.get(*status) == Some(&model::Category::Todo);
        let own = self.board.workflow.get(project).and_then(|statuses| statuses.iter().find(todo));
        let status = own.or_else(|| self.board.listed.iter().find(todo)).map_or("To Do", String::as_str);
        (status, model::Category::Todo)
    }

    /// Whether the showing view is a board, not a list.
    fn boarded(&self) -> bool {
        self.view().is_some_and(|view| view.board)
    }

    /// Whether the main screen is showing, as a board.
    fn on_board(&self) -> bool {
        self.screen == Screen::Main && self.boarded()
    }

    /// Shows another view's tab, and goes back to where you were in it.
    fn show_tab(&mut self, tab: usize) {
        let Some(title) = self.views.get(tab).map(|view| view.title.clone()) else { return };
        if let Some(leaving) = self.view().map(|view| view.title.clone()) {
            let here = TabAt { list: std::mem::take(&mut self.list_at), card: self.board_at, scroll: self.board_scroll };
            self.tabs_at.insert(leaving, here);
        }
        let there = self.tabs_at.remove(&title).unwrap_or_default();
        (self.list_at, self.board_at, self.board_scroll, self.board_anchor) = (there.list, there.card, there.scroll, None);
        self.tab = tab;
        save_item(TAB_KEY, &title);
        // The rows are another view's now, so nothing carries over from the last frame.
        (self.list_rows, self.list_titles) = (Rows::default(), Vec::new());
        self.snap = true;
        self.label_buttons();
        self.relayout();
        self.reveal_tab();
        self.fetch_ahead();
    }

    /// The cursor over the rows that show. The board keeps its own.
    fn at(&self) -> &Cursor {
        match &self.screen {
            Screen::Issue(key) if self.issue_views.contains_key(key) => &self.issue_views[key].at,
            _ => &self.list_at,
        }
    }

    fn at_mut(&mut self) -> &mut Cursor {
        match &self.screen {
            Screen::Issue(key) => &mut self.issue_views.entry(key.clone()).or_default().at,
            Screen::Main => &mut self.list_at,
        }
    }

    fn mode(&self) -> Mode {
        let selecting = if self.on_board() { self.board_anchor.is_some() } else { self.at().anchor.is_some() };
        if selecting && !self.striped() { Mode::Visual } else { Mode::Normal }
    }

    /// Whether the cursor is on the strip of tabs.
    fn striped(&self) -> bool {
        self.on_strip && self.screen == Screen::Main
    }

    /// The board's selected cards: the cursor's column, and its cards from the anchor to the cursor.
    fn selected_cards(&self) -> Option<(usize, std::ops::RangeInclusive<usize>)> {
        let (c, i) = self.board_at;
        self.board_anchor.map(|anchor| (c, anchor.min(i)..=anchor.max(i)))
    }

    /// How tall the part of the screen above the status line is.
    fn view_h(&self) -> f64 {
        self.size.1 - STATUS_H
    }

    fn key(&mut self, e: &KeyboardEvent) {
        self.close_menu();
        // A new issue asked for with the mouse, then left, isn't what the next key is about.
        self.new_in = None;
        let Some(key) = keymap::event_key(&e.key(), e.ctrl_key(), e.alt_key(), e.meta_key(), e.shift_key()) else {
            return;
        };
        // The plan asks a yes or no question, so y and n answer it whatever they're bound to.
        let answer = match (key.as_str(), &self.plan) {
            ("y", Some(plan)) if !plan.started => Some(Action::Write),
            ("n", Some(_)) => Some(Action::Back),
            _ => None,
        };
        if let Some(action) = answer {
            e.prevent_default();
            self.run(action, None);
        } else if self.feed(key) {
            e.prevent_default();
        }
        self.draw();
    }

    /// Takes a key, and runs what it completes. Returns whether the key was used.
    fn feed(&mut self, key: String) -> bool {
        self.cancel_timeout();
        loop {
            let mode = self.mode();
            let keymap = if self.screen == Screen::Main { &self.keymap.0 } else { &self.keymap.1 };
            match self.typed.feed(keymap, mode, &key) {
                Fed::Unused => return false,
                Fed::Used => return true,
                Fed::Wait => {
                    self.timeout_id = web_sys::window().unwrap().set_timeout_with_callback_and_timeout_and_arguments_0(&self.timeout, SEQUENCE_TIMEOUT_MS).ok();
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
        let mode = self.mode();
        let keymap = if self.screen == Screen::Main { &self.keymap.0 } else { &self.keymap.1 };
        if let Some((action, count)) = self.typed.timeout(keymap, mode) {
            self.run(action, count);
        }
        self.draw();
    }

    /// Clears a new status message after a moment. A newer message replaces it and restarts the wait.
    fn time_message(&mut self) {
        if self.message == self.timed_message {
            return;
        }
        let window = web_sys::window().unwrap();
        if let Some(id) = self.message_timer.take() {
            window.clear_timeout_with_handle(id);
        }
        self.timed_message = self.message.clone();
        if !self.message.is_empty() {
            self.message_timer = window.set_timeout_with_callback_and_timeout_and_arguments_0(&self.clear_message, MESSAGE_MS).ok();
        }
    }

    fn cancel_timeout(&mut self) {
        if let Some(id) = self.timeout_id.take() {
            web_sys::window().unwrap().clear_timeout_with_handle(id);
        }
    }

    /// Where you are, for the jump list: the screen and its cursor's row.
    fn place(&self) -> (Screen, usize) {
        (self.screen.clone(), self.at().row)
    }

    fn run(&mut self, action: Action, count: Option<usize>) {
        if self.plan.is_some() {
            return self.run_plan(action, count);
        }
        // A command that needs text asks for it on the command line. The others that aren't about the
        // cursor's row run the same from anywhere.
        let command = commands::of(action);
        match command.takes {
            Takes::Count => {}
            Takes::Asks => return self.open_cmd(&format!("{} ", command.name)),
            Takes::Nothing | Takes::Text => return self.say(action, ""),
        }
        // With nothing selected, a key that moves brings the cursor back, and one that acts on the cursor's
        // row only shows where it is. Keys that need no row just run.
        if self.no_cursor {
            use Action::*;
            let rowless = matches!(action, Command | Help | Undo | Redo | Write | Back | Deselect | Center | JumpBack | JumpForward);
            let acts = matches!(action, Open | Done | Yank | Fold | FoldOpen | FoldClose | Browse | Visual);
            self.no_cursor = rowless;
            if acts {
                return;
            }
        }
        // Selecting starts a selection at the cursor and moves. With standard keys, a plain move drops it.
        let (action, selecting) = match action {
            Action::SelectDown => (Action::Down, true),
            Action::SelectUp => (Action::Up, true),
            action => (action, false),
        };
        let (standard, board, strip) = (self.standard, self.on_board(), self.on_strip);
        let at = if board { self.board_at.1 } else { self.at().row };
        let anchor = if board { &mut self.board_anchor } else { &mut self.at_mut().anchor };
        if selecting && !strip {
            *anchor = anchor.or(Some(at));
        } else if standard && motion_of(action).is_some() {
            *anchor = None;
        }
        let here = self.place();
        self.run_action(action, count);
        // A big move goes in the jump list, if it went anywhere. Open and back count only when they change
        // screens, not when Enter folds a heading.
        let switched = matches!(action, Action::Open | Action::Back) && self.screen != here.0;
        let jumped = switched || matches!(action, Action::Top | Action::Bottom | Action::NextObject | Action::PrevObject | Action::SearchNext | Action::SearchPrev);
        if jumped && self.place() != here {
            self.jumps.record(here);
        }
    }

    fn run_action(&mut self, action: Action, count: Option<usize>) {
        let n = count.unwrap_or(1);
        match action {
            Action::JumpBack => {
                for _ in 0..n {
                    let here = self.place();
                    if let Some(to) = self.jumps.back(here) {
                        self.jump_to(to);
                    }
                }
            }
            Action::JumpForward => {
                for _ in 0..n {
                    if let Some(to) = self.jumps.forward() {
                        self.jump_to(to);
                    }
                }
            }
            Action::Center => {
                let view_h = self.view_h();
                match self.screen.clone() {
                    Screen::Main => center(&self.list_rows, &mut self.list_at, view::TOP_H, view_h),
                    Screen::Issue(key) => center(&self.laid.rows, &mut self.issue_views.entry(key).or_default().at, 0.0, view_h),
                }
            }
            Action::Command => self.open_cmd(""),
            Action::Help => self.open_help(),
            Action::Export => move_data("exportData", "jira"),
            Action::Import => move_data("importData", "jira"),
            Action::Search => self.open_search(),
            Action::SearchNext => self.find(true, n),
            Action::SearchPrev => self.find(false, n),
            Action::Yank => self.yank(),
            Action::Write => self.open_plan(),
            Action::Undo => (0..n).for_each(|_| self.time_travel(History::undo)),
            Action::Redo => (0..n).for_each(|_| self.time_travel(History::redo)),
            Action::Back => self.show(Screen::Main),
            Action::NextView | Action::PrevView => {
                let (views, n) = (self.views.len().max(1), n % self.views.len().max(1));
                self.show_tab((self.tab + if action == Action::NextView { n } else { views - n }) % views);
            }
            // Each press clears one thing: the selection, then search highlights, then the message.
            Action::Deselect => {
                let selected = if self.on_board() { self.board_anchor.take() } else { self.at_mut().anchor.take() };
                if selected.is_none() && !std::mem::take(&mut self.highlight) {
                    self.message.clear();
                }
            }
            Action::Browse => match self.focused().first().and_then(|key| self.shown.get(key)) {
                Some(issue) => open_url(&issue.url),
                None => self.message = "Put the cursor on an issue".into(),
            },
            Action::EditView if self.screen == Screen::Main => self.edit_view(),
            // The keys that put the caret in text write what the cursor is on: on the strip the view's filter,
            // on a new issue its summary, and on any other issue a comment.
            Action::Insert if self.screen == Screen::Main && self.on_strip => self.edit_view(),
            // In an open issue, what the cursor's row holds: its summary, a detail, its description, a
            // comment of yours.
            Action::Insert if matches!(self.screen, Screen::Issue(_)) && self.edit_row(self.at().row) => {}
            Action::Insert if self.focused().iter().any(|key| model::is_new(key)) => self.run(Action::Summary, None),
            Action::Insert => self.run(Action::Comment, None),
            _ => match self.screen.clone() {
                Screen::Main if self.on_strip => self.run_strip(action),
                Screen::Main if self.boarded() => self.run_board(action, count),
                Screen::Main => self.run_list(action, count),
                Screen::Issue(key) => self.run_issue(&key, action, count),
            },
        }
    }

    /// The key of the issue on list row `row`.
    fn key_at(&self, row: usize) -> Option<&String> {
        match self.list_rows.rows.get(row)? {
            ListRow::Item(_, i) => self.found().get(*i),
            ListRow::Group(_) => None,
        }
    }

    /// The key of the issue on the board's card `i` of column `c`.
    fn card_key(&self, (c, i): (usize, usize)) -> Option<&String> {
        self.found().get(*self.columns.get(c)?.cards.get(i)?)
    }

    /// The issues a command acts on: the open one, the board's card, or the list's selected rows.
    fn focused(&self) -> Vec<String> {
        let mut keys: Vec<String> = match &self.screen {
            Screen::Issue(key) => vec![key.clone()],
            Screen::Main if self.no_cursor || self.on_strip => Vec::new(),
            Screen::Main if self.boarded() => {
                let (c, cards) = self.selected_cards().unwrap_or((self.board_at.0, self.board_at.1..=self.board_at.1));
                cards.filter_map(|i| self.card_key((c, i)).cloned()).collect()
            }
            Screen::Main => self.list_at.range().filter_map(|row| self.key_at(row).cloned()).collect(),
        };
        keys.dedup();
        keys
    }

    fn run_list(&mut self, action: Action, count: Option<usize>) {
        let cursor = self.list_at.row;
        if let Some(motion) = motion_of(action) {
            let next = modeline::rows::motion(&self.list_rows, cursor, motion, count, self.size.1, &|_| true).unwrap_or(cursor);
            // Up from the first row is the strip of tabs.
            if action == Action::Up && next == cursor && self.list_at.anchor.is_none() {
                return self.on_strip = true;
            }
            return self.move_list(next);
        }
        if matches!(action, Action::NextObject | Action::PrevObject) {
            let heading = |row: ListRow| matches!(row, ListRow::Group(_));
            let next = (0..count.unwrap_or(1)).fold(cursor, |c, _| find(&self.list_rows.rows, c, action == Action::NextObject, heading).unwrap_or(c));
            return self.move_list(next);
        }
        let on_heading = matches!(self.list_rows.rows.get(cursor), Some(ListRow::Group(_)));
        match action {
            Action::Visual => self.list_at.anchor = self.list_at.anchor.xor(Some(cursor)),
            Action::Fold | Action::FoldOpen | Action::FoldClose | Action::FoldAll | Action::UnfoldAll => self.fold_list(action),
            Action::Open if on_heading => self.fold_list(Action::Fold),
            Action::Open => {
                if let Some(key) = self.key_at(cursor).cloned() {
                    self.open_issue(key);
                }
            }
            Action::Done => self.remove_new(),
            _ => {}
        }
    }

    /// Folds or unfolds the heading the cursor is on or under, or every heading. The cursor stays on what it
    /// was on, or moves to the heading that folded it away.
    fn fold_list(&mut self, action: Action) {
        let rows = &self.list_rows.rows;
        let Some(&was) = rows.get(self.list_at.row) else { return };
        let Some(group) = view::heading_over(rows, self.list_at.row) else { return };
        let fold = self.list_titles[group].fold.clone();
        match action {
            Action::FoldAll => self.list_folds.extend(self.list_titles.iter().map(|h| h.fold.clone())),
            Action::UnfoldAll => self.list_titles.iter().for_each(|h| _ = self.list_folds.remove(&h.fold)),
            Action::FoldOpen => _ = self.list_folds.remove(&fold),
            Action::FoldClose => _ = self.list_folds.insert(fold.clone()),
            _ if !self.list_folds.remove(&fold) => _ = self.list_folds.insert(fold.clone()),
            _ => {}
        }
        save(FOLDS_KEY, &self.list_folds);
        self.list_at.anchor = None;
        self.layout_list();
        let rows = &self.list_rows.rows;
        let heading = rows.iter().position(|row| matches!(row, ListRow::Group(g) if self.list_titles[*g].fold == fold));
        let row = rows.iter().position(|&row| row == was).filter(|_| matches!(was, ListRow::Item(..))).or(heading);
        self.move_list(row.unwrap_or(0));
    }

    /// What keys do with the cursor on the strip of tabs: move along it, go back down into the view, edit the
    /// showing view's filter, or remove it.
    fn run_strip(&mut self, action: Action) {
        match action {
            Action::Left | Action::PrevObject if self.tab > 0 => self.show_tab(self.tab - 1),
            Action::Right | Action::NextObject if self.tab + 1 < self.views.len() => self.show_tab(self.tab + 1),
            Action::Down | Action::HalfDown | Action::PageDown => self.on_strip = false,
            Action::Bottom => {
                self.on_strip = false;
                self.run_action(Action::Bottom, None);
            }
            Action::Open => self.edit_view(),
            Action::Done => self.remove_view(),
            _ => {}
        }
    }

    /// Opens the command line on the showing view's command, to change its JQL: the caret is at its end.
    fn edit_view(&mut self) {
        let Some(view) = self.view() else { return };
        let line = format!("view \"{}\" {}", view.title, view.jql);
        self.open_cmd(&line);
    }

    /// Takes the showing view out of the config, with what says how it shows. Undo puts it back.
    fn remove_view(&mut self) {
        let Some(title) = self.view().map(|view| view.title.clone()) else { return };
        if self.views.len() < 2 {
            return self.message = "The last view stays. :view adds another".into();
        }
        if self.set_config(rc::without(&self.rc, &title)) {
            self.message = format!("Removed {title}");
        }
    }

    /// Moves the showing view's tab `by` places along the strip, by moving its line in the config.
    fn move_view(&mut self, by: isize) {
        let Some(title) = self.view().map(|view| view.title.clone()) else { return };
        self.set_config(rc::moved(&self.rc, &title, by));
    }

    fn move_list(&mut self, row: usize) {
        self.list_at.row = row;
        reveal(&self.list_rows, &mut self.list_at, view::TOP_H, self.size.1 - STATUS_H, ITEM_H);
        self.fetch_ahead();
    }

    fn run_board(&mut self, action: Action, count: Option<usize>) {
        let n = count.unwrap_or(1);
        let (c, i) = self.board_at;
        let cards = |c: usize| self.columns.get(c).map_or(0, |column| column.cards.len());
        // The next column with cards in it, to one side.
        let beside = |from: usize, forward: bool| {
            let mut others: Box<dyn Iterator<Item = usize>> = if forward { Box::new(from + 1..self.columns.len()) } else { Box::new((0..from).rev()) };
            others.find(|&c| cards(c) > 0)
        };
        let across = |forward: bool| (0..n).fold(c, |c, _| beside(c, forward).unwrap_or(c));
        let last = cards(c).saturating_sub(1);
        // How many cards fit down the screen.
        let page = ((self.view_h() - view::BOARD_TOP - view::COLUMN_HEAD) / (view::CARD_H + view::CARD_GAP)).floor().max(1.0) as usize;
        if matches!(action, Action::Left | Action::Right | Action::NextObject | Action::PrevObject) {
            self.board_anchor = None;
        }
        let to = match action {
            Action::Down => (c, (i + n).min(last)),
            // Up from the first card is the strip of tabs.
            Action::Up if i == 0 && self.board_anchor.is_none() => return self.on_strip = true,
            Action::Up => (c, i.saturating_sub(n)),
            Action::Visual => return self.board_anchor = self.board_anchor.xor(Some(i)),
            Action::Top => (c, count.map_or(0, |k| (k - 1).min(last))),
            Action::Bottom => (c, count.map_or(last, |k| (k - 1).min(last))),
            Action::HalfDown => (c, (i + n * page.div_ceil(2)).min(last)),
            Action::HalfUp => (c, i.saturating_sub(n * page.div_ceil(2))),
            Action::PageDown => (c, (i + n * page).min(last)),
            Action::PageUp => (c, i.saturating_sub(n * page)),
            Action::Right | Action::NextObject => (across(true), i),
            Action::Left | Action::PrevObject => (across(false), i),
            Action::Open => {
                if let Some(key) = self.card_key(self.board_at).cloned() {
                    self.open_issue(key);
                }
                return;
            }
            Action::Done => return self.remove_new(),
            _ => return,
        };
        self.move_board((to.0, to.1.min(cards(to.0).saturating_sub(1))));
    }

    /// Puts the board's cursor on a card, and scrolls just enough to show it and its column's heading.
    fn move_board(&mut self, to: (usize, usize)) {
        self.board_at = to;
        let w = view::column_w(self.size.0, self.columns.len());
        let (x, y) = (view::column_x(to.0, w), view::card_y(to.1));
        let (board_w, board_h) = view::board_size(&self.columns, w);
        let (sx, sy) = self.board_scroll;
        let sx = sx.min(x - render::PAD).max(x + w + render::PAD - self.size.0);
        // The first card comes with everything above it. The rest stay clear of the tabs.
        let top = if to.1 == 0 { 0.0 } else { y - view::CARD_GAP - view::TABS_H };
        let sy = sy.min(top).max(y + view::CARD_H + view::CARD_GAP - self.view_h());
        self.board_scroll = (sx.clamp(0.0, (board_w - self.size.0).max(0.0)), sy.clamp(0.0, (board_h - self.view_h()).max(0.0)));
        self.fetch_ahead();
    }

    fn run_issue(&mut self, key: &str, action: Action, count: Option<usize>) {
        let cursor = self.at().row;
        let Some(&row) = self.laid.rows.rows.get(cursor) else { return };
        if let Some(motion) = motion_of(action) {
            let next = modeline::rows::motion(&self.laid.rows, cursor, motion, count, self.size.1, &|_| true);
            return self.move_issue(key, next.unwrap_or(cursor));
        }
        let starts = |row: IssueRow| matches!(row, IssueRow::Description | IssueRow::Comments | IssueRow::Author(_) | IssueRow::Draft(_));
        if matches!(action, Action::NextObject | Action::PrevObject) {
            let next = (0..count.unwrap_or(1)).fold(cursor, |c, _| find(&self.laid.rows.rows, c, action == Action::NextObject, starts).unwrap_or(c));
            return self.move_issue(key, next);
        }
        let view = self.issue_views.entry(key.to_string()).or_default();
        match action {
            Action::Visual => view.at.anchor = view.at.anchor.xor(Some(cursor)),
            Action::Fold | Action::FoldOpen | Action::FoldClose | Action::FoldAll | Action::UnfoldAll => self.fold_issue(key, action),
            Action::Open => self.open_row(key, cursor, row),
            Action::Done => match (row, self.comment_at(key, row)) {
                (IssueRow::Draft(d) | IssueRow::DraftLine(d, _), _) => self.set_draft(&[key.to_string()], Some(d), ""),
                // A comment of yours is deleted when the plan is written. Doing it again takes that back.
                (_, Some((id, true))) => self.edit_detail(key, "delete your comment on", |change, _| match change.deleted.iter().position(|deleted| *deleted == id) {
                    Some(at) => _ = change.deleted.remove(at),
                    None => change.deleted.push(id.clone()),
                }),
                (_, Some((_, false))) => self.message = "Only your own comments can be deleted".into(),
                _ => self.remove_new(),
            },
            _ => {}
        }
    }

    /// Does what Enter does on a row of an open issue: edits a detail, folds a heading or a comment, opens a
    /// <details> or follows a link, or writes a comment.
    fn open_row(&mut self, key: &str, i: usize, row: IssueRow) {
        match row {
            // Enter on a parent goes to it. The keys that edit change it.
            IssueRow::Field(Field::Parent) if self.shown.get(key).is_some_and(|issue| !issue.parent.is_empty()) => {
                if let Some(parent) = self.shown.get(key).and_then(|issue| model::parse_key(issue.parent.split(' ').next()?)) {
                    self.open_issue(parent);
                }
            }
            IssueRow::Description | IssueRow::Comments | IssueRow::Author(_) => self.fold_issue(key, Action::Fold),
            IssueRow::Text(block, _) => {
                let line = self.laid.lines.get(i).and_then(Option::as_ref);
                let link = line.and_then(|line| line.spans.iter().find_map(|span| span.url.clone()));
                match (line.and_then(|line| line.details), link) {
                    (Some(nth), _) => self.toggle_details(key, (block, nth)),
                    (None, Some(url)) => self.follow(&url),
                    (None, None) => {}
                }
            }
            IssueRow::Draft(d) | IssueRow::DraftLine(d, _) => {
                let text = self.edits.get(key).and_then(|change| change.comments.get(d)).cloned().unwrap_or_default();
                self.open_comment(vec![key.to_string()], Some(d), &text);
            }
            IssueRow::Compose => self.open_comment(vec![key.to_string()], None, ""),
            // An issue's summary, details and missing description are changed from where they show.
            IssueRow::Title | IssueRow::Field(_) | IssueRow::Extra(_) | IssueRow::Empty => _ = self.edit_row(i),
        }
    }

    /// The comment the open issue's `row` is of or in, if it's one Jira has: its id, and whether it's yours.
    fn comment_at(&self, key: &str, row: IssueRow) -> Option<(String, bool)> {
        let c = match row {
            IssueRow::Author(c) => c,
            IssueRow::Text(block, _) if block > 0 => block - 1,
            _ => return None,
        };
        let comment = self.details.get(key)?.comments.get(c)?;
        Some((comment.id.clone(), comment.author.id == self.board.me.id))
    }

    /// Starts editing what row `i` of the open issue holds, where it can be edited from its row: the
    /// summary on the command line, a detail by the command that sets it, with what it holds now to change,
    /// and the description or a comment of yours in the panel. Says whether the row is one of those.
    fn edit_row(&mut self, i: usize) -> bool {
        let Screen::Issue(key) = self.screen.clone() else { return false };
        let Some(&row) = self.laid.rows.rows.get(i) else { return false };
        let ask = |app: &mut Self, action: Action| app.open_cmd(&format!("{} ", commands::of(action).name));
        let detail = self.details.get(&key);
        // A field set the general way: Jira's id for it and its name.
        let general = match row {
            IssueRow::Field(field) => view::field_id(field, &self.board.fields, detail).map(|id| (id, field.label().to_string())),
            IssueRow::Extra(n) => detail.and_then(|detail| detail.extras().get(n).map(|meta| (meta.id.clone(), meta.name.clone()))),
            _ => None,
        };
        match row {
            IssueRow::Title => {
                let summary = self.shown.get(&key).map(|issue| issue.summary.clone()).unwrap_or_default();
                self.open_cmd(&format!("summary {summary}"));
            }
            IssueRow::Field(Field::Status) => ask(self, Action::Status),
            IssueRow::Field(Field::Assignee) => ask(self, Action::Assign),
            IssueRow::Field(Field::Sprint) => ask(self, Action::Sprint),
            IssueRow::Field(Field::Priority) => ask(self, Action::Priority),
            IssueRow::Field(Field::Labels) => ask(self, Action::Labels),
            IssueRow::Field(Field::Components) => ask(self, Action::Components),
            IssueRow::Field(Field::Versions) => ask(self, Action::Versions),
            IssueRow::Field(_) | IssueRow::Extra(_) => match (general, detail) {
                (_, None) => self.message = LOADING.into(),
                (Some((id, name)), Some(detail)) => match detail.meta.iter().find(|meta| meta.id == id) {
                    Some(meta) => self.set_field(std::slice::from_ref(&key), &meta.slug(), ""),
                    None => self.message = format!("Jira doesn't let {name} be set on this issue"),
                },
                (None, Some(_)) => self.message = "Jira sets this itself".into(),
            },
            IssueRow::Description | IssueRow::Text(0, _) | IssueRow::Empty => self.open_rich(&key, RichOf::Description),
            _ => match self.comment_at(&key, row) {
                Some((id, true)) => self.open_rich(&key, RichOf::Comment(id)),
                _ => return false,
            },
        }
        true
    }

    /// Opens the panel on rich text of the issue `key`, as markdown: what you've staged for it, or what
    /// Jira has.
    fn open_rich(&mut self, key: &str, what: RichOf) {
        let new = self.edits.get(key).and_then(|change| change.new.as_ref());
        let (change, detail) = (self.edits.get(key), self.details.get(key));
        let found = match (&what, new, detail) {
            (RichOf::Description, Some(new), _) => Some(("Description of the new issue".to_string(), Rich { markdown: new.description.clone(), kept: Vec::new() })),
            (RichOf::Description, None, Some(detail)) => Some((format!("Description of {key}"), change.and_then(|change| change.description.clone()).unwrap_or_else(|| Rich::of(&detail.doc)))),
            (RichOf::Comment(id), _, Some(detail)) => detail.comments.iter().find(|comment| comment.id == *id).map(|comment| (format!("Your comment on {key}"), change.and_then(|change| change.edited.get(id).cloned()).unwrap_or_else(|| Rich::of(&comment.doc)))),
            (RichOf::Field(id), _, Some(detail)) => detail.meta.iter().find(|meta| meta.id == *id).map(|meta| {
                let held = change.and_then(|change| change.fields.get(id)).map(|set| &set.to).or(detail.values.get(id));
                let rich = match held {
                    Some(model::Value::Rich(rich)) => rich.clone(),
                    _ => Rich::default(),
                };
                (format!("{} of {key}", meta.name), rich)
            }),
            _ => None,
        };
        let Some((title, rich)) = found else { return self.message = LOADING.into() };
        self.editing = Editing::Rich { key: key.to_string(), what, kept: rich.kept };
        self.panel.open(&title, &rich.markdown, &page::plain);
    }

    /// Stages rich text of the issue `key`, which has been checked to be something Jira can take.
    fn set_rich(&mut self, key: &str, what: RichOf, rich: Rich) {
        if model::is_new(key) {
            return self.edit_new(&[key.to_string()], |new| new.description = rich.markdown.clone());
        }
        self.edit_detail(key, "write to", |change, detail| match &what {
            RichOf::Description => change.description = Some(rich.clone()),
            RichOf::Comment(id) => _ = change.edited.insert(id.clone(), rich.clone()),
            RichOf::Field(id) => {
                if let Some(meta) = detail.meta.iter().find(|meta| meta.id == *id) {
                    change.fields.insert(id.clone(), model::Set { name: meta.name.clone(), kind: meta.kind, to: model::Value::Rich(rich.clone()), was: detail.has(id) });
                }
            }
        });
    }

    /// Stages a change to what the issue `key` has beyond its row: its description, comments and other
    /// fields. `f` makes it, given what Jira has. What's set back to what Jira has is no longer a change.
    fn edit_detail(&mut self, key: &str, what: &str, f: impl Fn(&mut Change, &Detail)) {
        if self.planning() {
            return;
        }
        let Some(detail) = self.details.get(key) else { return self.message = LOADING.into() };
        let change = self.edits.entry(key.to_string()).or_default();
        f(change, detail);
        model::settle_detail(change, detail);
        if *change == Change::default() {
            self.edits.remove(key);
        }
        self.changed();
        self.did(what, &[key.to_string()]);
    }

    /// Sets the field called `field` on each of `keys` to what `value` says. A field with a command of its
    /// own is set by that; with no value, the command line opens on what the field holds, to change it.
    fn set_field(&mut self, keys: &[String], field: &str, value: &str) {
        let own = [("summary", Action::Summary), ("status", Action::Status), ("assignee", Action::Assign), ("priority", Action::Priority), ("sprint", Action::Sprint), ("labels", Action::Labels), ("components", Action::Components), ("fix-versions", Action::Versions)];
        let field = field.to_lowercase();
        if let Some((_, action)) = own.iter().find(|(name, _)| *name == field) {
            return if value.is_empty() { self.run(*action, None) } else { self.say(*action, value) };
        }
        let Some(key) = keys.first() else { return self.did("", &[]) };
        if field == "description" {
            return self.open_rich(key, RichOf::Description);
        }
        // Local time's distance from UTC, for a time typed without one.
        let minutes = -js_sys::Date::new_0().get_timezone_offset() as i32;
        let zone = format!("{}{:02}{:02}", if minutes < 0 { '-' } else { '+' }, minutes.abs() / 60, minutes.abs() % 60);
        let people = self.known_people();
        for key in keys {
            let Some(detail) = self.details.get(key) else {
                self.ensure_issue(key);
                return self.message = format!("Still finding out what can be set on {key}. Try again in a moment");
            };
            let Some(meta) = detail.meta.iter().find(|meta| meta.slug() == field).cloned() else {
                let names: Vec<String> = own.iter().map(|(name, _)| name.to_string()).chain(detail.meta.iter().map(model::Meta::slug)).collect();
                return self.message = format!("{key} has no field called {field} to set. There's {}", names.join(", "));
            };
            let staged = self.edits.get(key).and_then(|change| change.fields.get(&meta.id)).map(|set| &set.to);
            let now = staged.or(detail.values.get(&meta.id)).map(model::Value::typed).unwrap_or_default();
            match (meta.kind, value.is_empty()) {
                (model::Kind::Rich, _) => return self.open_rich(key, RichOf::Field(meta.id)),
                (_, true) => return self.open_cmd(&format!("set {} {now}", meta.slug())),
                _ => {}
            }
            match model::parse(&meta, value, &people, &zone) {
                Ok(to) => self.edit_detail(key, &format!("set {} of", meta.name.to_lowercase()), |change, detail| _ = change.fields.insert(meta.id.clone(), model::Set { name: meta.name.clone(), kind: meta.kind, to: to.clone(), was: detail.has(&meta.id) })),
                Err(e) => return self.message = e,
            }
        }
    }

    /// Opens or closes a <details> of the open issue, by its block and which of the block's it is.
    fn toggle_details(&mut self, key: &str, details: (usize, usize)) {
        let open = &mut self.issue_views.entry(key.to_string()).or_default().details;
        if !open.remove(&details) {
            open.insert(details);
        }
        self.layout_issue();
    }

    /// Folds or unfolds the heading or comment the cursor is on or in, or all of them.
    fn fold_issue(&mut self, key: &str, action: Action) {
        let Some(&was) = self.laid.rows.rows.get(self.at().row) else { return };
        let all: BTreeSet<IssueRow> = self.laid.rows.rows.iter().filter_map(|&row| view::fold_of(row)).collect();
        let folds = &mut self.issue_views.entry(key.to_string()).or_default().folds;
        match (action, view::fold_of(was)) {
            (Action::FoldAll, _) => *folds = all,
            (Action::UnfoldAll, _) => folds.clear(),
            (Action::FoldOpen, Some(fold)) => _ = folds.remove(&fold),
            (Action::FoldClose, Some(fold)) => _ = folds.insert(fold),
            (_, Some(fold)) if !folds.remove(&fold) => _ = folds.insert(fold),
            _ => {}
        }
        self.layout_issue();
        // The cursor stays on its row, or goes to what folded it away.
        let rows = &self.laid.rows.rows;
        let at = |row: IssueRow| rows.iter().position(|&r| r == row);
        let row = at(was).or_else(|| at(view::fold_of(was)?)).or_else(|| at(IssueRow::Comments));
        self.issue_views.entry(key.to_string()).or_default().at.anchor = None;
        self.move_issue(key, row.unwrap_or(0));
    }

    fn move_issue(&mut self, key: &str, row: usize) {
        let view_h = self.view_h();
        let at = &mut self.issue_views.entry(key.to_string()).or_default().at;
        at.row = self.laid.rows.land(row);
        reveal(&self.laid.rows, at, 0.0, view_h, 3.0 * LINE_H);
    }

    /// Fetches the issue under the cursor ahead of time, and the ones just around it, so opening them is
    /// instant.
    fn fetch_ahead(&mut self) {
        let keys: Vec<String> = match self.boarded() {
            true => (0..3).filter_map(|k| self.card_key((self.board_at.0, self.board_at.1 + k)).cloned()).collect(),
            false => (self.list_at.row.saturating_sub(1)..=self.list_at.row + 3).filter_map(|row| self.key_at(row).cloned()).collect(),
        };
        for key in keys {
            self.ensure_issue(&key);
        }
    }

    fn jump_to(&mut self, (screen, row): (Screen, usize)) {
        if let Screen::Issue(key) = &screen {
            self.ensure_issue(key);
        }
        self.show(screen.clone());
        match screen {
            Screen::Main => {
                self.list_at.anchor = None;
                self.move_list(row.min(self.list_rows.rows.len().saturating_sub(1)));
            }
            Screen::Issue(key) => {
                self.issue_views.entry(key.clone()).or_default().at.anchor = None;
                self.move_issue(&key, row);
            }
        }
    }

    /// Goes where `url` leads: to the issue here when it's one of this site's, else to the page in the browser.
    fn follow(&mut self, url: &str) {
        let site = self.shown.values().next().and_then(|issue| issue.url.split("/browse/").next()).unwrap_or_default();
        match model::parse_key(url).filter(|_| !site.is_empty() && url.starts_with(&format!("{site}/browse/"))) {
            Some(key) => self.open_issue(key),
            None => open_url(url),
        }
    }

    fn open_issue(&mut self, key: String) {
        self.ensure_issue(&key);
        self.show(Screen::Issue(key));
    }

    /// Goes to what the URL names: an issue, or the views. The browser's back and forward buttons come here.
    fn follow_url(&mut self) {
        match url_issue() {
            Some(key) if self.screen != Screen::Issue(key.clone()) => self.open_issue(key),
            None if self.screen != Screen::Main => self.show(Screen::Main),
            _ => {}
        }
        self.draw();
    }

    fn show(&mut self, screen: Screen) {
        self.screen = screen;
        // The URL names the issue on screen, so a reload comes back to it and the browser's back button leaves it.
        let on = match &self.screen {
            Screen::Issue(key) => Some(key.clone()),
            Screen::Main => None,
        };
        if on != url_issue() {
            let window = web_sys::window().unwrap();
            let url = on.map_or(window.location().pathname().unwrap_or_default(), |key| format!("#{key}"));
            let _ = window.history().and_then(|history| history.push_state_with_url(&JsValue::NULL, "", Some(&url)));
        }
        (self.hover_arrow, self.hover) = (None, None);
        self.snap = true;
        self.label_buttons();
        self.relayout();
    }

    /// Selects nothing: the cursor hides until a key or a click puts it somewhere.
    fn hide_cursor(&mut self) {
        self.no_cursor = true;
        self.at_mut().anchor = None;
    }

    /// What to say a command did to the issues `keys`: "assign A-1", or "assign 3 issues".
    fn did(&mut self, what: &str, keys: &[String]) {
        (self.list_at.anchor, self.board_anchor) = (None, None);
        self.message = match keys {
            [] => "Open an issue, or put the cursor on one".into(),
            [key] => format!("{what} {key}"),
            _ => format!("{what} {} issues", keys.len()),
        };
    }

    /// Makes an issue with `summary` in the showing view, as an edit like any other: in `group` if the mouse
    /// asked for one, else in the cursor's group. It starts with what puts it there, and with what the
    /// view's JQL plainly asks of its issues, so it shows where it was made.
    fn new_issue(&mut self, summary: &str, group: Option<Group>) {
        let (Some(view), false) = (self.view().cloned(), self.planning()) else { return };
        let summary = summary.trim();
        if summary.is_empty() {
            return self.message = "A new issue needs a summary".into();
        }
        let group = group.or_else(|| match view.board {
            true => self.columns.get(self.board_at.0).map(|column| column.group.clone()),
            false => view::heading_over(&self.list_rows.rows, self.list_at.row).map(|g| self.list_titles[g].group.clone()),
        });
        // The project is the cursor's issue's, or the view's other issues', or what the JQL or the config say.
        let presets = model::presets(&view.jql);
        let written = |key: &&String| !model::is_new(key);
        let near = self.focused().first().filter(written).or(self.found().iter().find(written)).map(|key| model::project_of(key).to_string());
        let Some(project) = near.or(presets.project).or(Some(self.project.clone()).filter(|project| !project.is_empty())) else {
            return self.message = "Which project? Say :project KEY, or put project = KEY in the view's filter".into();
        };
        let key = model::new_key(&self.edits);
        let new = NewIssue { project: project.clone(), kind: self.issue_type.clone(), summary: summary.to_string(), description: String::new(), view: view.title.clone() };
        let base = model::fresh(&key, &new, self.start(&project));
        // Only one sprint running leaves no doubt which `openSprints()` means.
        let running = self.known_sprints().into_iter().find(|sprint| presets.open_sprint && self.board.active == [sprint.id]);
        let me = Some(self.board.me.clone()).filter(|me| presets.mine && !me.is_nobody());
        self.edits.insert(key.clone(), Change { new: Some(new), ..Change::default() });
        model::stage(&mut self.edits, &base, |change| {
            change.labels.add = presets.labels.clone();
            (change.assignee, change.sprint) = (me, running);
            match group.map(|group| (group.stands, group.key)) {
                Some((Stands::Sprint(sprint), _)) => change.sprint = Some(sprint),
                Some((Stands::Person(who), _)) => change.assignee = Some(who),
                Some((Stands::Status, status)) if view.group == Grouping::Status => change.status = Some(status),
                _ => {}
            }
        });
        self.ensure_types(&project);
        self.changed();
        // The cursor goes to it.
        self.on_strip = false;
        self.layout_board(Some(key.clone()));
        if let Some(row) = (0..self.list_rows.rows.len()).find(|&row| self.key_at(row) == Some(&key)).filter(|_| !view.board) {
            self.list_at.anchor = None;
            self.move_list(row);
        }
        self.message = format!("New {} in {project}, not written yet", self.issue_type);
    }

    /// Changes each of the issues `keys` that isn't written yet as `f` says, or says why not.
    fn edit_new(&mut self, keys: &[String], f: impl Fn(&mut NewIssue)) {
        if self.planning() {
            return;
        }
        let unwritten: Vec<&String> = keys.iter().filter(|key| model::is_new(key)).collect();
        if unwritten.is_empty() {
            return self.message = WRITTEN.into();
        }
        for key in unwritten {
            if let Some(new) = self.edits.get_mut(key).and_then(|change| change.new.as_mut()) {
                f(new);
            }
        }
        self.changed();
    }

    /// Takes back the issues a command acts on that aren't written yet. Undo brings them back.
    fn remove_new(&mut self) {
        let unwritten: Vec<String> = self.focused().into_iter().filter(|key| model::is_new(key)).collect();
        if unwritten.is_empty() || self.planning() {
            return self.message = NOT_A_DRAFT.into();
        }
        unwritten.iter().for_each(|key| _ = self.edits.remove(key));
        (self.list_at.anchor, self.board_anchor) = (None, None);
        self.changed();
        self.message = if unwritten.len() == 1 { "Removed the new issue".into() } else { format!("Removed {} new issues", unwritten.len()) };
        if matches!(&self.screen, Screen::Issue(key) if unwritten.contains(key)) {
            self.show(Screen::Main);
        }
    }

    /// Asks Jira which types of issue `project` takes, once, to offer them.
    fn ensure_types(&mut self, project: &str) {
        if self.types.contains_key(project) {
            return;
        }
        self.types.insert(project.to_string(), Vec::new());
        let (proxy, project) = (self.proxy.clone(), project.to_string());
        spawn_local(async move {
            let types = api::call(&proxy, "GET", &jira::types_path(&project), None).await.map(|text| jira::types(&text));
            with_app(|app| match types {
                Ok(types) => _ = app.types.insert(project, types),
                // Asked again the next time an issue is made there.
                Err(_) => _ = app.types.remove(&project),
            });
        });
    }

    /// Whether a plan is up, which nothing may change the edits under: it says so.
    fn planning(&mut self) -> bool {
        if self.plan.is_some() {
            self.message = "Close the plan first".into();
        }
        self.plan.is_some()
    }

    /// Stages a change to each of the issues `keys`. `f` makes it, given the issue as it shows now.
    fn edit(&mut self, keys: &[String], what: &str, f: impl Fn(&Issue, &mut Change)) {
        if self.planning() {
            return;
        }
        for key in keys {
            if let (Some(has), Some(shown)) = (self.has(key), self.shown.get(key)) {
                model::stage(&mut self.edits, &has, |change| f(shown, change));
            }
        }
        self.changed();
        self.did(what, keys);
    }

    /// The statuses the issues `keys` can move to: where the one issue's workflow leads, once that's known,
    /// or else every status seen.
    fn statuses_for(&self, keys: &[String]) -> Vec<String> {
        let ways = match keys {
            [key] => self.details.get(key).map(|detail| &detail.transitions).filter(|ways| !ways.is_empty()),
            _ => None,
        };
        let order = self.board.status_order();
        match ways {
            Some(ways) => order.into_iter().filter(|status| ways.iter().any(|way| &way.to == status)).collect(),
            None => order,
        }
    }

    /// Moves the issues `keys` to `status`, unless one's workflow is known not to lead there.
    fn set_status(&mut self, keys: &[String], status: String) {
        let stuck = |key: &&String| {
            let has = self.board.issues.get(*key).is_some_and(|issue| issue.status == status);
            self.details.get(*key).is_some_and(|detail| !detail.transitions.is_empty() && !has && !detail.transitions.iter().any(|way| way.to == status))
        };
        if let Some(key) = keys.iter().find(stuck) {
            let from = self.board.issues.get(key).map_or("", |issue| &issue.status);
            return self.message = format!("{key} can't move to {status} from {from}");
        }
        self.edit(keys, &format!("{status}:"), |_, change| change.status = Some(status.clone()));
    }

    /// Moves the issues a command acts on a status along the board, or back.
    fn step_status(&mut self, forward: bool) {
        let keys = self.focused();
        let Some(key) = keys.first() else { return self.did("", &[]) };
        let Some(now) = self.shown.get(key).map(|issue| issue.status.clone()) else { return };
        // The statuses the issue's workflow leads to, once that's known. Until then, its project's.
        let all = model::groups(Grouping::Status, &self.board, std::slice::from_ref(key), &self.shown);
        let ways: Vec<&String> = self.details.get(key).map(|detail| detail.transitions.iter().map(|way| &way.to).collect()).unwrap_or_default();
        let has = self.board.issues.get(key).map(|issue| &issue.status);
        let statuses: Vec<&String> = all.iter().map(|group| &group.key).filter(|status| ways.is_empty() || ways.contains(status) || Some(*status) == has).collect();
        let at = statuses.iter().position(|status| **status == now);
        let to = at.and_then(|at| if forward { statuses.get(at + 1) } else { statuses.get(at.checked_sub(1)?) });
        match to {
            Some(status) => self.set_status(&keys, status.to_string()),
            None => self.message = format!("No status {} {now} to move to", if forward { "after" } else { "before" }),
        }
    }

    /// The sprints issues can go to: the open ones, and any an issue is in.
    fn known_sprints(&self) -> Vec<Sprint> {
        let mut seen = BTreeSet::new();
        self.board.sprints.iter().chain(self.shown.values().map(|issue| &issue.sprint)).filter(|sprint| !sprint.is_none() && seen.insert(sprint.id)).cloned().collect()
    }

    /// Moves the issues `keys` into the group `to` of the showing view: what dropping them on it does.
    fn move_to_group(&mut self, keys: &[String], to: &Group) {
        match (self.view().map(|view| view.group), &to.stands) {
            (Some(Grouping::Status), _) => self.set_status(keys, to.key.clone()),
            (Some(Grouping::Sprint), Stands::Sprint(sprint)) => self.edit(keys, &format!("{}:", sprint.shown()), |_, change| change.sprint = Some(sprint.clone())),
            (Some(Grouping::Assignee), Stands::Person(who)) => self.edit(keys, &format!("{}:", who.shown()), |_, change| change.assignee = Some(who.clone())),
            // A group that doesn't say what it stands for is nowhere to move to.
            (Some(Grouping::Sprint | Grouping::Assignee), _) => self.message = format!("Can't tell what {} stands for, so nothing moved", to.title),
            _ => {}
        }
    }

    /// The group the issues the mouse picked up would go into where it is now: another group than theirs.
    fn drop_target(&self) -> Option<&Group> {
        let carry = self.carry.as_ref().filter(|carry| carry.since.is_some())?;
        let (x, y) = carry.now;
        if y < view::TABS_H {
            return None;
        }
        let group = match self.boarded() {
            true => {
                let w = view::column_w(self.size.0, self.columns.len());
                &self.columns.get(view::column_at(self.columns.len(), w, x + self.board_scroll.0)?)?.group
            }
            false => &self.list_titles.get(view::heading_over(&self.list_rows.rows, self.list_row_under(y)?)?)?.group,
        };
        let grouping = self.view()?.group;
        let elsewhere = |key: &String| self.shown.get(key).is_some_and(|issue| grouping.of(issue) != group.key);
        carry.keys.iter().any(elsewhere).then_some(group)
    }

    /// Everyone seen so far: you, who has or reported an issue, and who Jira found for :assign.
    fn known_people(&self) -> Vec<Person> {
        let listed = self.board.issues.values().flat_map(|issue| [&issue.assignee, &issue.reporter]);
        let mut people: Vec<Person> = std::iter::once(&self.board.me).chain(&self.people.1).chain(listed).filter(|person| !person.is_nobody()).cloned().collect();
        let mut seen = BTreeSet::new();
        people.retain(|person| seen.insert(person.id.clone()));
        people
    }

    /// Adds a comment to write to each of `keys`, or with `replaces`, changes that draft of theirs: to
    /// `text`, or to nothing, which deletes it.
    fn set_draft(&mut self, keys: &[String], replaces: Option<usize>, text: &str) {
        if self.planning() {
            return;
        }
        let text = text.trim();
        for key in keys {
            let Some(has) = self.has(key) else { continue };
            model::stage(&mut self.edits, &has, |change| match replaces {
                Some(d) if d < change.comments.len() && text.is_empty() => _ = change.comments.remove(d),
                Some(d) if d < change.comments.len() => change.comments[d] = text.to_string(),
                _ if !text.is_empty() => change.comments.push(text.to_string()),
                _ => {}
            });
        }
        self.changed();
        if replaces.is_none() && !text.is_empty() {
            self.did("comment on", keys);
        }
    }

    /// Runs what was typed on the command line.
    fn command(&mut self, line: &str) {
        let name = line.split_whitespace().next().unwrap_or_default();
        let (command, arg) = commands::split(line).unzip();
        // Words after a command that only has subcommands are one of them, or a count.
        let words: Vec<&str> = commands::subs(command.map_or("", |c| c.name)).map(|(word, _)| word).collect();
        match (command, arg.flatten()) {
            (None, _) if name.is_empty() => {}
            (None, _) => self.message = format!("Not a command: {name}"),
            (Some(command), Some(arg)) if !words.is_empty() && command.takes == Takes::Count && arg.parse::<usize>().is_err() => self.message = format!("Say {} {}", command.name, words.join(", ")),
            (Some(_), Some(_)) if self.plan.is_some() => self.message = "Close the plan first".into(),
            // A command that a config can hold is kept in yours. A new view's tab is the one that shows.
            (Some(command), Some(arg)) if command.action == Action::View => {
                let title = modeline::rc::titled(arg).map(|(title, _)| title.to_string());
                if title.as_ref().is_some_and(|title| title.contains('"')) {
                    return self.message = QUOTED.into();
                }
                let new = !self.views.iter().any(|view| Some(&view.title) == title.as_ref());
                self.configure(&format!("view {arg}"));
                if let Some(tab) = self.views.iter().position(|view| Some(&view.title) == title.as_ref()).filter(|_| new) {
                    self.show_tab(tab);
                }
            }
            (Some(command), Some(arg)) if command.name.ends_with("map") => self.configure(&format!("{} {arg}", command.name)),
            // With nothing after its name, a command does what its key does: one that needs text asks for it.
            (Some(command), None) => self.run(command.action, None),
            (Some(command), Some(arg)) => self.say(command.action, arg),
        }
    }

    /// Runs a command with `arg`, the text typed after its name.
    fn say(&mut self, action: Action, arg: &str) {
        let name = commands::of(action).name;
        let keys = self.focused();
        // A group the mouse asked for a new issue in is for the command that follows, whatever it is.
        let asked_in = self.new_in.take();
        match action {
            Action::New => self.new_issue(arg, asked_in),
            Action::Summary if arg.trim().is_empty() => self.message = "An issue needs a summary".into(),
            // An issue Jira has takes a new summary as an edit like any other.
            Action::Summary => {
                let (new, written): (Vec<String>, Vec<String>) = keys.iter().cloned().partition(|key| model::is_new(key));
                if !new.is_empty() {
                    self.edit_new(&new, |new| new.summary = arg.trim().to_string());
                }
                if !written.is_empty() {
                    self.edit(&written, "change the summary of", |_, change| change.summary = Some(arg.trim().to_string()));
                }
            }
            Action::Set => {
                let (field, value) = arg.trim().split_once(' ').unwrap_or((arg.trim(), ""));
                self.set_field(&keys, field, value.trim());
            }
            Action::Kind => {
                // The project's types, once Jira has said them. Until then any name is taken.
                let project = keys.iter().find_map(|key| self.edits.get(key)?.new.as_ref()).map(|new| new.project.clone()).unwrap_or_default();
                let known = self.types.get(&project).filter(|types| !types.is_empty());
                match known.map_or(Ok(arg.trim().to_string()), |types| model::pick(arg, types, "type")) {
                    Ok(kind) => self.edit_new(&keys, |new| new.kind = kind.clone()),
                    Err(e) => self.message = e,
                }
            }
            Action::Describe => match keys.first() {
                Some(key) => self.open_rich(key, RichOf::Description),
                None => self.did("", &[]),
            },
            Action::Refresh if arg.is_empty() => self.refresh(),
            Action::Refresh => match model::parse_key(arg) {
                Some(key) => self.open_issue(key),
                None => self.message = format!("Not an issue: {arg}"),
            },
            // In an issue, only its edits go.
            Action::Discard => {
                self.message = match &self.screen {
                    Screen::Main => {
                        self.edits.clear();
                        "Dropped all edits".into()
                    }
                    Screen::Issue(key) => {
                        self.edits.remove(key);
                        format!("Dropped the edits to {key}")
                    }
                };
                self.changed();
            }
            Action::Search if !arg.is_empty() => {
                self.search = Some(arg.to_string());
                self.run(Action::SearchNext, None);
            }
            Action::Status => match model::pick(arg, &self.statuses_for(&keys), "status") {
                Ok(status) => self.set_status(&keys, status),
                Err(e) => self.message = e,
            },
            Action::Sprint => {
                let sprints = self.known_sprints();
                let names: Vec<String> = sprints.iter().map(|sprint| sprint.name.clone()).chain(["none".to_string()]).collect();
                match model::pick(arg, &names, "sprint") {
                    Ok(name) => {
                        let sprint = sprints.into_iter().find(|sprint| sprint.name == name).unwrap_or_default();
                        self.edit(&keys, &format!("{}:", sprint.shown()), |_, change| change.sprint = Some(sprint.clone()));
                    }
                    Err(e) => self.message = e,
                }
            }
            Action::StatusNext | Action::StatusPrev => self.step_status(action == Action::StatusNext),
            Action::Unassign => self.edit(&keys, "unassign", |_, change| change.assignee = Some(Person::default())),
            Action::Assign => {
                let people = self.known_people();
                // "me" is you and nobody else, even before Jira has said who you are.
                let to_me = arg.trim().eq_ignore_ascii_case("me");
                if to_me && self.board.me.is_nobody() {
                    return self.message = "Still finding out who you are. Try again in a moment".into();
                }
                let me = to_me.then(|| self.board.me.clone());
                let names: Vec<String> = people.iter().map(|person| person.name.clone()).collect();
                let who = me.map(Ok).unwrap_or_else(|| model::pick(arg, &names, "one").map(|name| people.into_iter().find(|person| person.name == name).unwrap_or_default()));
                match who {
                    Ok(who) => self.edit(&keys, &format!("assign to {}:", who.name), |_, change| change.assignee = Some(who.clone())),
                    Err(e) => self.message = e,
                }
            }
            // Jira says which priorities there are. Until it has, any name is taken.
            Action::Priority => match Some(&self.board.priorities).filter(|all| !all.is_empty()).map_or(Ok(arg.trim().to_string()), |all| model::pick(arg, all, "priority")) {
                Ok(priority) => self.edit(&keys, &format!("priority {priority}:"), |_, change| change.priority = Some(priority.clone())),
                Err(e) => self.message = e,
            },
            Action::Labels => self.edit(&keys, name, |_, change| change.labels = model::list_edit(&change.labels, arg, false)),
            Action::Components => self.edit(&keys, name, |_, change| change.components = model::list_edit(&change.components, arg, true)),
            Action::Versions => self.edit(&keys, name, |_, change| change.versions = model::list_edit(&change.versions, arg, true)),
            Action::Comment => match keys {
                keys if keys.is_empty() => self.did("", &[]),
                keys if arg.is_empty() => self.open_comment(keys, None, ""),
                keys => self.set_draft(&keys, None, arg),
            },
            // How the showing view shows, kept in the config. The cursor stays on its issue.
            Action::Layout | Action::Group => {
                let Some(view) = self.view() else { return };
                let to = match (action, arg) {
                    (Action::Layout, "") => if view.board { "list" } else { "board" },
                    (Action::Layout, "list" | "board") => arg,
                    (Action::Layout, _) => return self.message = "Say layout list, layout board, or just layout to switch".into(),
                    _ if Grouping::named(arg).is_some() => arg,
                    _ => return self.message = "Say group status, sprint, assignee or none".into(),
                };
                self.configure(&format!("{name} \"{}\" {to}", view.title));
                self.message = if action == Action::Group { format!("Grouped by {to}") } else { String::new() };
                self.layout_board(keys.first().cloned());
                let row = (0..self.list_rows.rows.len()).find(|&row| self.key_at(row) == keys.first());
                if let Some(row) = row.filter(|_| !self.boarded()) {
                    self.list_at.anchor = None;
                    self.move_list(row);
                }
            }
            Action::TabLeft => self.move_view(-1),
            Action::TabRight => self.move_view(1),
            Action::Rename => {
                let (Some(from), to) = (self.view().map(|view| view.title.clone()), arg.trim().trim_matches('"')) else { return };
                if to.contains('"') {
                    return self.message = QUOTED.into();
                }
                if to.is_empty() || self.views.iter().any(|view| view.title == to) {
                    return self.message = "Give the view a name no other view has".into();
                }
                // What it found goes with it, so the tab isn't empty until the next search answers.
                if let Some(keys) = self.board.found.remove(&from) {
                    self.board.found.insert(to.to_string(), keys);
                }
                self.set_config(rc::renamed(&self.rc, &from, to));
            }
            Action::Tab => {
                let titles: Vec<String> = self.views.iter().map(|view| view.title.clone()).collect();
                match model::pick(arg, &titles, "view") {
                    Ok(title) => self.show_tab(titles.iter().position(|t| *t == title).unwrap_or(0)),
                    Err(e) => self.message = e,
                }
            }
            Action::Filter => {
                self.filter = arg.trim().to_string();
                self.message = if self.filter.is_empty() { "Showing everything".into() } else { format!("Showing only: {}", self.filter) };
                self.relayout();
            }
            Action::Keys => match arg {
                "vim" | "standard" => {
                    self.configure(&format!("keys {arg}"));
                    self.message = format!("Using {arg} keys");
                }
                _ => self.message = "Say which: keys vim, or keys standard".into(),
            },
            Action::Font | Action::MonoFont | Action::FontSize | Action::Proxy | Action::Project | Action::IssueType | Action::Color => self.configure(format!("{name} {arg}").trim()),
            // With no name, the next theme.
            Action::Theme => {
                let names = modeline::theme::names();
                let next = names[(names.iter().position(|name| *name == self.theme_name).unwrap_or(0) + 1) % names.len()];
                self.configure(&format!("theme {}", if arg.trim().is_empty() { next } else { arg.trim() }));
                self.message = format!("Theme: {}", self.theme_name);
            }
            Action::Config => self.open_config(),
            // The rest take a count, like `:down 3`.
            _ => self.run(action, arg.parse().ok()),
        }
    }

    /// Moves to the `n`th next (or previous) row or card matching the last search, unfolding what hides it.
    fn find(&mut self, forward: bool, n: usize) {
        let Some(query) = self.search.clone() else { return };
        self.highlight = true;
        let not_found = format!("Not found: {query}");
        let hop = |texts: &[String], from: usize| (0..n).try_fold(from, |at, _| search(texts, at, &query, forward));
        match self.screen.clone() {
            Screen::Main if self.boarded() => {
                let cards: Vec<(usize, usize)> = self.columns.iter().enumerate().flat_map(|(c, column)| (0..column.cards.len()).map(move |i| (c, i))).collect();
                let texts: Vec<String> = cards.iter().map(|&card| self.card_key(card).and_then(|key| self.shown.get(key)).map(render::item_text).unwrap_or_default()).collect();
                let from = cards.iter().position(|&card| card == self.board_at).unwrap_or(0);
                match hop(&texts, from) {
                    Some(to) => self.move_board(cards[to]),
                    None => self.message = not_found,
                }
            }
            Screen::Main => {
                // Folded headings are searched too, and the ones over the match unfold.
                let mut open = self.list_folds.clone();
                self.list_titles.iter().for_each(|heading| _ = open.remove(&heading.fold));
                let (full, titles) = self.list(&open);
                let texts = self.list_texts(&full.rows, &titles);
                let is = |row: &ListRow| match (row, self.list_rows.rows.get(self.list_at.row)) {
                    (ListRow::Group(a), Some(ListRow::Group(b))) => titles[*a].fold == self.list_titles[*b].fold,
                    (row, at) => Some(row) == at,
                };
                let from = full.rows.iter().position(is).unwrap_or(0);
                let Some(to) = hop(&texts, from) else { return self.message = not_found };
                if let Some(g) = view::heading_over(&full.rows, to) {
                    self.list_folds.remove(&titles[g].fold);
                }
                let fold = match full.rows[to] {
                    ListRow::Group(g) => Some(titles[g].fold.clone()),
                    ListRow::Item(..) => None,
                };
                self.layout_list();
                let found = |row: &ListRow| match row {
                    ListRow::Group(g) => Some(&self.list_titles[*g].fold) == fold.as_ref(),
                    item => *item == full.rows[to],
                };
                let row = self.list_rows.rows.iter().position(found).unwrap_or(0);
                self.move_list(row);
            }
            Screen::Issue(key) => {
                let none = BTreeSet::new();
                let full = self.lay_out(&key, &none);
                let texts = self.issue_texts(&key, &full);
                let from = full.rows.rows.iter().position(|row| Some(row) == self.laid.rows.rows.get(self.at().row)).unwrap_or(0);
                let Some(to) = hop(&texts, from) else { return self.message = not_found };
                let folds = &mut self.issue_views.entry(key.clone()).or_default().folds;
                folds.remove(&IssueRow::Comments);
                if let Some(fold) = view::fold_of(full.rows.rows[to]) {
                    folds.remove(&fold);
                }
                self.layout_issue();
                let row = self.laid.rows.rows.iter().position(|&row| row == full.rows.rows[to]).unwrap_or(0);
                self.issue_views.entry(key.clone()).or_default().at.anchor = None;
                self.move_issue(&key, row);
            }
        }
    }

    /// The text search looks through in each of the list's `rows`: all it shows.
    fn list_texts(&self, rows: &[ListRow], titles: &[Heading]) -> Vec<String> {
        let text = |row: &ListRow| match row {
            ListRow::Group(g) => render::group_text(&titles[*g]),
            ListRow::Item(_, i) => self.found().get(*i).and_then(|key| self.shown.get(key)).map(render::item_text).unwrap_or_default(),
        };
        rows.iter().map(text).collect()
    }

    /// The text search looks through in each row of the open issue `key`, laid out as `laid`.
    fn issue_texts(&self, key: &str, laid: &Laid) -> Vec<String> {
        let (Some(issue), detail) = (self.shown.get(key), self.details.get(key)) else { return Vec::new() };
        let text = |(row, line): (&IssueRow, &Option<modeline::markdown::Line>)| match row {
            IssueRow::Title => format!("{} {} {}", issue.summary, render::subtitle(issue), issue.status),
            IssueRow::Field(field) => format!("{} {}", field.label(), render::field_text(*field, issue)),
            IssueRow::Extra(n) => detail.and_then(|detail| detail.extras().get(*n).map(|meta| format!("{} {}", meta.name, detail.has(&meta.id)))).unwrap_or_default(),
            IssueRow::Description => "Description".into(),
            IssueRow::Comments => "Comments".into(),
            IssueRow::Empty => "No description".into(),
            IssueRow::Author(c) => detail.and_then(|detail| detail.comments.get(*c)).map(|comment| comment.author.name.clone()).unwrap_or_default(),
            IssueRow::Draft(_) => "Your comment not written yet".into(),
            IssueRow::Compose => render::COMPOSE.into(),
            IssueRow::Text(..) | IssueRow::DraftLine(..) => line.as_ref().map(|line| line.spans.iter().map(|span| span.text.as_str()).collect()).unwrap_or_default(),
        };
        laid.rows.rows.iter().zip(&laid.lines).map(text).collect()
    }

    /// Copies to the clipboard: the issues' links on the main screen, or in an issue the selected rows' text,
    /// or its link from its title.
    fn yank(&mut self) {
        let lines: Vec<String> = match self.screen.clone() {
            Screen::Main => self.focused().iter().filter_map(|key| self.shown.get(key)).map(|issue| issue.url.clone()).collect(),
            Screen::Issue(key) => {
                let texts = self.issue_texts(&key, &self.laid);
                let range = self.at().range();
                let range = *self.laid.rows.unit(*range.start()).start()..=*self.laid.rows.unit(*range.end()).end();
                let line = |i: usize| match self.laid.rows.rows.get(i)? {
                    IssueRow::Title => self.shown.get(&key).map(|issue| issue.url.clone()),
                    _ => texts.get(i).cloned(),
                };
                range.filter_map(line).collect()
            }
        };
        if lines.is_empty() {
            return;
        }
        if let Some(window) = web_sys::window() {
            let _ = window.navigator().clipboard().write_text(&lines.join("\n"));
        }
        self.message = if lines.len() == 1 { format!("Copied {}", lines[0]) } else { format!("Copied {} lines", lines.len()) };
        // Like vim, a yank ends the selection. With standard keys, copying leaves it.
        if !self.standard {
            self.at_mut().anchor = None;
        }
    }

    /// What writing from here would send. In an issue, only its edits are written.
    fn to_write(&self) -> Vec<Vec<Op>> {
        let here = |chain: &Vec<Op>| match &self.screen {
            Screen::Main => true,
            Screen::Issue(key) => chain.first().map(Op::key) == Some(key),
        };
        model::plan(&self.edits).into_iter().filter(here).collect()
    }

    fn open_plan(&mut self) {
        let chains = self.to_write();
        if chains.is_empty() {
            self.message = if self.screen == Screen::Main { "Nothing to write" } else { "Nothing to write for this issue" }.into();
            return;
        }
        self.plan = Some(Plan::new(chains, |op| self.describe(op)));
    }

    /// A line of the plan: what the call does, to which issue.
    fn describe(&self, op: &Op) -> String {
        let what = match op {
            // Everything the new issue is made with, so nothing is set that the plan doesn't show.
            Op::Create { new, assignee, fields, .. } => {
                let who = (!assignee.is_nobody()).then(|| format!("for {}", assignee.name));
                let priority = fields.priority.as_ref().map(|priority| format!("priority {priority}"));
                let described = (!new.description.trim().is_empty()).then(|| "with a description".to_string());
                let parts = [who, priority, fields.labels.shown("labels"), fields.components.shown("components"), fields.versions.shown("fix versions"), described];
                std::iter::once(format!("create {} in {}", new.kind, new.project)).chain(parts.into_iter().flatten()).collect::<Vec<_>>().join(" · ")
            }
            Op::Fields { key, fields } => {
                let priority = fields.priority.as_ref().map(|priority| format!("priority {priority}"));
                let or_none = |value: &str| if value.is_empty() { "none".to_string() } else { value.to_string() };
                let has = self.board.issues.get(key).map(|issue| issue.summary.clone()).unwrap_or_default();
                let summary = fields.summary.as_ref().map(|summary| format!("summary: {has} → {summary}"));
                let description = fields.description.as_ref().map(|_| "description".to_string());
                // Each field from what it was to what it will be. If Jira's has changed since, the plan says
                // so, since the write would put yours over it.
                let set = fields.set.iter().map(|(id, set)| {
                    let now = self.details.get(key).map(|detail| detail.has(id)).filter(|now| *now != set.was);
                    let meanwhile = now.map(|now| format!(" (Jira now has {})", or_none(&now))).unwrap_or_default();
                    Some(format!("{}: {} → {}{meanwhile}", set.name.to_lowercase(), or_none(&set.was), or_none(&set.to.shown())))
                });
                let parts = [summary, description, priority, fields.labels.shown("labels"), fields.components.shown("components"), fields.versions.shown("fix versions")];
                parts.into_iter().chain(set).flatten().collect::<Vec<_>>().join(" · ")
            }
            Op::EditComment { body, .. } => format!("change your comment: {}", body.markdown.lines().next().unwrap_or_default()),
            Op::DeleteComment { key, id } => {
                let comment = self.details.get(key).and_then(|detail| detail.comments.iter().find(|comment| comment.id == *id));
                format!("delete your comment: {}", comment.map_or("", |comment| comment.body.lines().next().unwrap_or_default()))
            }
            Op::Assign { to, .. } if to.is_nobody() => "unassign".into(),
            Op::Assign { to, .. } => format!("assign to {}", to.name),
            Op::Sprint { to, .. } if to.is_none() => "take out of its sprint".into(),
            Op::Sprint { to, .. } => format!("move to sprint {}", to.name),
            Op::Transition { to, .. } => format!("move to {to}"),
            Op::Comment { body, .. } => format!("comment: {}", body.lines().next().unwrap_or_default()),
        };
        // The summary is cut short, to leave room for why a call failed.
        let summary: String = self.shown.get(op.key()).map_or("", |issue| &issue.summary).chars().take(40).collect();
        format!("{what}    {}    {summary}", self.shown.get(op.key()).map_or(op.key(), render::key_text))
    }

    /// What keys do while the plan is up: move through it, drop an edit from it, go to the issue an edit is
    /// to, write it, or close it.
    fn run_plan(&mut self, action: Action, count: Option<usize>) {
        let Some(plan) = &mut self.plan else { return };
        let last = plan.ops.len().saturating_sub(1);
        let n = count.unwrap_or(1);
        let (idle, closable) = (!plan.started, !plan.started || plan.finished());
        match action {
            Action::Down | Action::SelectDown => plan.cursor = (plan.cursor + n).min(last),
            Action::Up | Action::SelectUp => plan.cursor = plan.cursor.saturating_sub(n),
            Action::Top => plan.cursor = count.map_or(0, |c| (c - 1).min(last)),
            Action::Bottom => plan.cursor = count.map_or(last, |c| (c - 1).min(last)),
            Action::Write if idle => self.start_write(),
            Action::Done if idle => self.drop_planned(),
            Action::Open if closable => {
                if let Some(key) = plan.at_cursor().map(|op| op.key().to_string()) {
                    self.plan = None;
                    self.jumps.record(self.place());
                    self.open_issue(key);
                }
            }
            Action::Back | Action::Deselect if closable => self.plan = None,
            Action::Command => self.open_cmd(""),
            _ => {}
        }
    }

    /// Takes the edit under the plan's cursor back, and shows what's left to write.
    fn drop_planned(&mut self) {
        let Some(plan) = self.plan.take() else { return };
        let Some(op) = plan.at_cursor() else { return };
        model::drop_op(&mut self.edits, op);
        self.changed();
        self.open_plan();
        if let Some(left) = &mut self.plan {
            left.cursor = plan.cursor.min(left.ops.len() - 1);
        }
    }

    fn start_write(&mut self) {
        let Some(plan) = self.plan.as_mut() else { return };
        plan.started = true;
        self.made.clear();
        for chain in plan.chains.clone() {
            let proxy = self.proxy.clone();
            let send = move |op: Op| {
                let proxy = proxy.clone();
                async move {
                    // A call about an issue this write has made is about the key Jira gave it.
                    let mut op = op;
                    with_app(|app| op = app.repointed(&op));
                    execute(&proxy, &op).await
                }
            };
            spawn_local(modeline::plan::write(chain, send, |i, op, step| with_app(|app| app.step_op(i, op, step))));
        }
    }

    /// Takes in how one of the plan's calls is going.
    /// The call `op`, about the key Jira gave its issue if this write made it.
    fn repointed(&self, op: &Op) -> Op {
        self.made.get(op.key()).map_or(op.clone(), |real| op.about(real))
    }

    fn step_op(&mut self, i: usize, op: &Op, step: Step<Option<(String, String)>>) {
        match step {
            Step::Running => self.set_op(i, OpState::Running),
            Step::Finished(result) => self.finish_op(i, op, result),
            Step::Skipped => self.set_op(i, OpState::skipped()),
        }
    }

    fn set_op(&mut self, i: usize, state: OpState) {
        if let Some(plan) = &mut self.plan {
            plan.ops[i].1 = state;
        }
        if let Some(written) = self.plan.as_ref().and_then(Plan::all_written) {
            self.message = format!("Wrote {written} changes");
            self.plan = None;
        }
        self.draw();
    }

    /// Folds a call that worked into what we know Jira has. A failed one stays in the edits.
    fn finish_op(&mut self, i: usize, op: &Op, result: Result<Option<(String, String)>, String>) {
        let op = &self.repointed(op);
        let state = match result {
            Ok(made) => {
                self.writes += 1;
                match (op, made) {
                    // A new issue is Jira's now, under its real key: it shows as that at once, and is asked
                    // for, to show as Jira has it.
                    (Op::Create { key, new, .. }, Some((real, url))) => {
                        let start = self.start(&new.project);
                        let start = (start.0.to_string(), start.1);
                        model::created(&mut self.board, &mut self.edits, op, &real, &url, (&start.0, start.1));
                        self.made.insert(key.clone(), real.clone());
                        if let Some(view) = self.issue_views.remove(key) {
                            self.issue_views.insert(real.clone(), view);
                        }
                        if self.screen == Screen::Issue(key.clone()) {
                            self.show(Screen::Issue(real.clone()));
                        }
                        self.ensure_issue(&real);
                    }
                    _ => model::written(&mut self.board, &mut self.edits, op),
                }
                // A comment shows as Jira has it, and a move changes where the issue can go next.
                let detail = matches!(op, Op::Fields { fields, .. } if fields.summary.is_some() || fields.description.is_some() || !fields.set.is_empty());
                if detail || matches!(op, Op::Comment { .. } | Op::Transition { .. } | Op::EditComment { .. } | Op::DeleteComment { .. }) {
                    self.stale.insert(op.key().to_string());
                    if self.screen == Screen::Issue(op.key().to_string()) {
                        self.ensure_issue(op.key());
                    }
                }
                // What's written can't be undone, so history starts over from here.
                self.history = History::new((self.edits.clone(), self.rc.clone()));
                self.persist();
                self.relayout();
                OpState::Done
            }
            Err(e) => {
                // The plan's line may not have room for all Jira said about an issue it wouldn't make.
                if matches!(op, Op::Create { .. }) {
                    self.message = format!("Jira didn't make the issue: {e}");
                }
                OpState::Failed(e)
            }
        };
        self.set_op(i, state);
    }

    fn time_travel(&mut self, step: fn(&mut History<Undoable>) -> Option<Undoable>) {
        let Some((edits, config)) = step(&mut self.history) else { return self.message = "Nothing more to undo or redo".into() };
        self.edits = edits;
        // A config that changed is read again: its views may have moved, or come or gone.
        if let Some(read) = Some(&config).filter(|config| **config != self.rc).and_then(|config| read_rc(config).ok()) {
            save_item(RC_KEY, &config);
            self.rc = config;
            self.apply(read, true);
        }
        self.persist();
        self.relayout();
    }

    /// Call after every edit.
    fn changed(&mut self) {
        self.history.record(&(self.edits.clone(), self.rc.clone()));
        self.persist();
        self.relayout();
    }

    /// Saves your edits and what the views found.
    fn persist(&self) {
        save(EDITS_KEY, &self.edits);
        save(BOARD_KEY, &self.board);
    }

    /// Lays out every screen again, from what Jira has and what you've changed.
    fn relayout(&mut self) {
        let statuses = &self.board.statuses;
        self.shown = self.board.issues.iter().map(|(key, issue)| (key.clone(), model::applied(issue, self.edits.get(key), statuses))).collect();
        self.tab = self.tab.min(self.views.len().saturating_sub(1));
        // The issues you've made and not written yet show among Jira's, as they will be, newest first in the
        // view they were made in. What an open one shows of itself is what you've given it.
        let unwritten: Vec<(&String, &Change, &NewIssue)> = self.edits.iter().filter_map(|(key, change)| Some((key, change, change.new.as_ref()?))).collect();
        self.details.retain(|key, _| !model::is_new(key));
        for (key, change, new) in &unwritten {
            let made = model::applied(&model::fresh(key, new, self.start(&new.project)), Some(change), statuses);
            self.shown.insert((*key).clone(), made);
            self.details.insert((*key).clone(), Detail { description: new.description.clone(), ..Detail::default() });
        }
        let title = self.view().map(|view| view.title.clone()).unwrap_or_default();
        let here = unwritten.iter().rev().filter(|(.., new)| new.view == title).map(|(key, ..)| (*key).clone());
        self.listed = here.chain(self.board.found.get(&title).into_iter().flatten().cloned()).collect();
        self.groups = model::groups(self.view().map(|view| view.group).unwrap_or_default(), &self.board, self.found(), &self.shown);
        self.layout_list();
        let on = self.card_key(self.board_at).cloned();
        self.layout_board(on);
        self.layout_issue();
        // Each tab says how many of its view's issues show.
        let fits = |key: &&String| self.shown.get(*key).is_some_and(|issue| model::narrows(&self.filter, issue, &self.board.me));
        let made_in = |view: &rc::View| self.edits.iter().filter(|(key, change)| change.new.as_ref().is_some_and(|new| new.view == view.title) && fits(key)).count();
        let count = |view: &rc::View| self.board.found.get(&view.title).map_or(0, |keys| keys.iter().filter(fits).count()) + made_in(view);
        self.tab_labels = self.views.iter().map(|view| (view.title.clone(), count(view))).collect();
        self.layout_tabs();
        let avatars: Vec<String> = self.known_people().into_iter().map(|person| person.avatar).collect();
        self.load_images(avatars);
    }

    /// Lays out the strip of tabs again, for what they say now.
    fn layout_tabs(&mut self) {
        let measure = |style, scale, c| self.measurer.measure(style, scale, c);
        self.strip.lay_out(&self.tab_labels, self.size.0, &measure);
    }

    /// Scrolls the strip so the showing view's tab is all in view.
    fn reveal_tab(&mut self) {
        self.layout_tabs();
        self.strip.reveal(self.tab);
    }

    /// Changes what the views found with `change`, and lays out again with the cursor and the selection on
    /// the issues they were on. Rows and cards are places in what a view found, so new finds move them.
    fn refound(&mut self, change: impl FnOnce(&mut Board)) {
        let row = self.list_at.row;
        let (on_row, row_anchor) = (self.key_at(row).cloned(), self.list_at.anchor.and_then(|anchor| self.key_at(anchor)).cloned());
        let (on_card, card_anchor) = (self.card_key(self.board_at).cloned(), self.board_anchor.and_then(|anchor| self.card_key((self.board_at.0, anchor))).cloned());
        // The places as they stand would be read against the new finds, so they go until they're known again.
        (self.list_at.anchor, self.board_anchor) = (None, None);
        change(&mut self.board);
        // What Jira already has is no longer yours to write.
        model::prune(&mut self.edits, &self.board.issues);
        self.history.record(&(self.edits.clone(), self.rc.clone()));
        save(EDITS_KEY, &self.edits);
        self.relayout();
        if let Some(cursor) = &on_row {
            let keys: Vec<Option<&str>> = (0..self.list_rows.rows.len()).map(|row| self.key_at(row).map(String::as_str)).collect();
            (self.list_at.row, self.list_at.anchor) = view::replaced(&keys, cursor, row_anchor.as_deref(), row);
            if !self.boarded() {
                self.move_list(self.list_at.row);
            }
        }
        if on_card.is_some() {
            self.layout_board(on_card.clone());
            let column = self.board_at.0;
            let cards = self.columns.get(column).map_or(0, |column| column.cards.len());
            let still = self.card_key(self.board_at) == on_card.as_ref();
            self.board_anchor = (0..cards).find(|&i| still && card_anchor.is_some() && self.card_key((column, i)) == card_anchor.as_ref());
        }
    }

    /// The showing view's list, with `folds` folded.
    fn list(&self, folds: &BTreeSet<String>) -> (Rows<ListRow>, Vec<Heading>) {
        let Some(view) = self.view() else { return Default::default() };
        let fits = |issue: &Issue| model::narrows(&self.filter, issue, &self.board.me);
        let found = view::Found { view: self.tab, title: &view.title, grouping: view.group, groups: &self.groups, keys: self.found(), issues: &self.shown, fits: &fits };
        view::list(&found, folds)
    }

    /// Lays out the list again, keeping the cursor on the same issue or heading.
    fn layout_list(&mut self) {
        let was = self.list_rows.rows.get(self.list_at.row).copied();
        let was_key = self.key_at(self.list_at.row).cloned();
        let was_fold = match was {
            Some(ListRow::Group(g)) => self.list_titles.get(g).map(|heading| heading.fold.clone()),
            _ => None,
        };
        (self.list_rows, self.list_titles) = self.list(&self.list_folds);
        let rows = &self.list_rows.rows;
        let same = match was {
            // The same issue, wherever a refresh or an edit put it.
            Some(ListRow::Item(..)) => (0..rows.len()).find(|&row| self.key_at(row) == was_key.as_ref()),
            _ => rows.iter().position(|row| matches!(row, ListRow::Group(g) if Some(&self.list_titles[*g].fold) == was_fold.as_ref())),
        };
        let last = rows.len().saturating_sub(1);
        self.list_at.row = same.unwrap_or(self.list_at.row.min(last));
        self.list_at.anchor = self.list_at.anchor.filter(|&anchor| anchor <= last);
        reveal(&self.list_rows, &mut self.list_at, view::TOP_H, self.size.1 - STATUS_H, ITEM_H);
    }

    /// Lays out the board again, keeping the cursor on the card for the issue `on`.
    fn layout_board(&mut self, on: Option<String>) {
        self.columns = match self.view() {
            Some(view) => {
                let fits = |issue: &Issue| model::narrows(&self.filter, issue, &self.board.me);
                view::board(&view::Found { view: self.tab, title: &view.title, grouping: view.group, groups: &self.groups, keys: self.found(), issues: &self.shown, fits: &fits })
            }
            None => Vec::new(),
        };
        let cards = || self.columns.iter().enumerate().flat_map(|(c, column)| (0..column.cards.len()).map(move |i| (c, i)));
        let same = cards().find(|&card| on.is_some() && self.card_key(card) == on.as_ref());
        // Without its card, the cursor stays in its column if that has cards, or goes to the first one that does.
        let (c, i) = self.board_at;
        let near = self.columns.get(c).filter(|column| !column.cards.is_empty()).map(|column| (c, i.min(column.cards.len() - 1)));
        let to = same.or(near).or_else(|| cards().next()).unwrap_or((0, 0));
        // A selection is of cards that are still there.
        self.board_anchor = self.board_anchor.filter(|anchor| self.columns.get(to.0).is_some_and(|column| *anchor < column.cards.len()));
        if self.on_board() {
            self.move_board(to);
        } else {
            self.board_at = to;
        }
    }

    /// The open issue `key`'s rows, with `folds` folded.
    fn lay_out(&self, key: &str, folds: &BTreeSet<IssueRow>) -> Laid {
        let measure = |style, scale, c| self.measurer.measure(style, scale, c);
        let none = BTreeSet::new();
        let details = self.issue_views.get(key).map_or(&none, |view| &view.details);
        let drafts = self.edits.get(key).map_or(&[][..], |change| &change.comments);
        let detail = self.details.get(key).map(|detail| model::shown_detail(detail, self.edits.get(key)));
        view::issue(detail.as_ref(), drafts, &view::Fit { width: self.size.0, measure: &measure, folds, details })
    }

    /// Lays out the open issue again, keeping the cursor in range.
    fn layout_issue(&mut self) {
        let Screen::Issue(key) = self.screen.clone() else { return };
        let folds = self.issue_views.entry(key.clone()).or_default().folds.clone();
        self.laid = self.lay_out(&key, &folds);
        let last = self.laid.rows.rows.len().saturating_sub(1);
        let at = &mut self.issue_views.entry(key).or_default().at;
        at.row = self.laid.rows.land(at.row.min(last));
        at.anchor = at.anchor.filter(|&anchor| anchor <= last);
        at.scroll = at.scroll.clamp(0.0, (self.laid.rows.height - self.size.1 + STATUS_H).max(0.0));
    }

    /// Starts loading pictures not yet loaded. Each redraws the screen when it arrives.
    fn load_images(&mut self, urls: impl IntoIterator<Item = String>) {
        for url in urls {
            if !url.is_empty() && !self.images.contains_key(&url) {
                let img = HtmlImageElement::new().unwrap();
                img.set_onload(Some(&self.redraw));
                img.set_src(&url);
                self.images.insert(url, img);
            }
        }
    }

    /// Fetches what's on screen again: in an issue, only it.
    fn refresh(&mut self) {
        match self.screen.clone() {
            Screen::Issue(key) => {
                self.stale.insert(key.clone());
                self.ensure_issue(&key);
            }
            Screen::Main => self.refresh_all(),
        }
    }

    /// Searches every view again. Each view's issues show as soon as its search answers. Then come the
    /// statuses of the issues' projects and the open sprints of their boards, for groups with nothing in them.
    fn refresh_all(&mut self) {
        // Every issue is fetched again when it's next shown.
        self.stale.extend(self.details.keys().cloned());
        if !self.loading.insert(VIEWS.into()) {
            // The one that's running asked with the views as they were: another follows it.
            self.refresh_again = true;
            return;
        }
        self.failed = None;
        let (proxy, views, known, wrote) = (self.proxy.clone(), self.views.clone(), self.board.fields.clone(), self.writes);
        spawn_local(async move {
            // Everything is asked for before any of it is waited on, but for the first time here: the
            // searches ask for the site's own sprint field, which has to be found first.
            let me = api::call(&proxy, "GET", jira::MYSELF, None);
            let priorities = api::call(&proxy, "GET", jira::PRIORITIES, None);
            let fields = api::call(&proxy, "GET", jira::ALL_FIELDS, None);
            let (ids, fields) = match known.sprint.is_empty() {
                true => (fields.await.map(|text| jira::field_ids(&text)).unwrap_or_default(), None),
                false => (known, Some(fields)),
            };
            let firsts: Vec<_> = views.iter().map(|view| api::call(&proxy, "POST", jira::SEARCH, Some(&jira::search_body(&view.jql, None, &ids)))).collect();
            // The fields as they are now, for next time.
            let ids = match fields {
                Some(fields) => fields.await.map(|text| jira::field_ids(&text)).ok().filter(|fresh| !fresh.sprint.is_empty()).unwrap_or(ids),
                None => ids,
            };
            match me.await.and_then(|text| jira::me(&text)) {
                Ok(me) => with_app(|app| (app.board.me, app.board.fields) = (me, ids.clone())),
                Err(e) => {
                    // The other calls are let finish, so none fails with nobody listening.
                    for first in firsts {
                        let _ = first.await;
                    }
                    let _ = priorities.await;
                    return with_app(|app| {
                        app.loading.remove(VIEWS);
                        app.refresh_again = false;
                        // Said in the message line too, since a board from last time may be showing.
                        app.message = format!("Couldn't refresh: {e}");
                        app.failed = Some(e);
                        app.draw();
                    });
                }
            }
            for (view, first) in views.iter().zip(firsts) {
                let found = search_all(&proxy, &view.jql, first, &ids).await;
                with_app(|app| {
                    match found {
                        // An answer from before a write would put back what the write changed.
                        Ok(_) if app.writes != wrote => app.refresh_again = true,
                        Ok(issues) => {
                            app.refound(|board| {
                                board.found.insert(view.title.clone(), issues.iter().map(|issue| issue.key.clone()).collect());
                                board.learn(issues);
                            });
                        }
                        Err(e) => app.message = format!("Couldn't search {}: {e}", view.title),
                    }
                    app.draw();
                });
            }
            let priorities = priorities.await.map(|text| jira::priorities(&text)).unwrap_or_default();
            let (mut projects, mut boards) = (BTreeSet::new(), BTreeSet::new());
            with_app(|app| {
                app.board.priorities = priorities;
                // Only what a view found stays, with what you've changed and what's open.
                let titles: BTreeSet<&String> = app.views.iter().map(|view| &view.title).collect();
                app.board.found.retain(|title, _| titles.contains(title));
                let listed: BTreeSet<&String> = app.board.found.values().flatten().collect();
                let (edits, screen) = (&app.edits, &app.screen);
                app.board.issues.retain(|key, _| listed.contains(key) || edits.contains_key(key) || *screen == Screen::Issue(key.clone()));
                projects = app.board.issues.keys().map(|key| model::project_of(key).to_string()).collect();
                boards = app.board.issues.values().map(|issue| issue.sprint.board).filter(|board| *board != 0).collect();
            });
            let statuses: Vec<_> = projects.iter().map(|project| api::call(&proxy, "GET", &jira::project_statuses_path(project), None)).collect();
            let sprints: Vec<_> = boards.iter().map(|board| api::call(&proxy, "GET", &jira::board_sprints_path(*board), None)).collect();
            // A project or board that won't answer leaves its groups to what the issues say.
            let mut workflow = BTreeMap::new();
            for (project, statuses) in projects.into_iter().zip(statuses) {
                if let Ok(text) = statuses.await {
                    workflow.insert(project, jira::project_statuses(&text));
                }
            }
            let mut open: Vec<Sprint> = Vec::new();
            let mut active: Vec<u64> = Vec::new();
            for sprints in sprints {
                let text = sprints.await.unwrap_or_default();
                active.extend(jira::active_sprints(&text));
                let listed = jira::sprints(&text);
                open.extend(listed.into_iter().filter(|sprint| !open.contains(sprint)).collect::<Vec<_>>());
            }
            with_app(|app| {
                app.loading.remove(VIEWS);
                // Statuses go in the order their workflows list them, ahead of any only an issue has.
                let seen = std::mem::take(&mut app.board.listed);
                for (name, category) in workflow.values().flatten() {
                    app.board.note_status(name, *category);
                }
                seen.iter().for_each(|name| app.board.note_status(name, None));
                app.board.workflow = workflow.into_iter().map(|(project, statuses)| (project, statuses.into_iter().map(|(name, _)| name).collect())).collect();
                active.dedup();
                (app.board.sprints, app.board.active) = (open, active);
                app.persist();
                app.relayout();
                app.fetch_ahead();
                if std::mem::take(&mut app.refresh_again) {
                    app.refresh_all();
                }
                app.draw();
            })
        });
    }

    /// Fetches an issue's description, comments and where it can move, unless we have them or they're on the way.
    fn ensure_issue(&mut self, key: &str) {
        // An issue that isn't written yet is nothing Jira knows of.
        if model::is_new(key) {
            return;
        }
        let fresh = self.details.contains_key(key) && !self.stale.contains(key);
        if fresh || !self.loading.insert(key.to_string()) {
            return;
        }
        let (proxy, key, ids, wrote) = (self.proxy.clone(), key.to_string(), self.board.fields.clone(), self.writes);
        spawn_local(async move {
            let issue = api::call(&proxy, "GET", &jira::issue_path(&key), None);
            let ways = api::call(&proxy, "GET", &jira::transitions_path(&key), None);
            let meta = api::call(&proxy, "GET", &jira::editmeta_path(&key), None);
            let (issue, ways, meta) = (issue.await, ways.await, meta.await);
            with_app(|app| {
                app.loading.remove(&key);
                // An answer from before a write is out of date: the issue is asked for again when it shows.
                if app.writes != wrote {
                    app.stale.insert(key.clone());
                    if app.screen == Screen::Issue(key.clone()) {
                        app.ensure_issue(&key);
                    }
                    return;
                }
                app.stale.remove(&key);
                match issue.and_then(|text| jira::detail(&text, &ids).map(|read| (read, text))) {
                    Ok(((issue, mut detail), text)) => {
                        // The issue still shows if Jira won't say what can be set: nothing can, then.
                        detail.meta = meta.map(|meta| jira::meta(&meta, &ids)).unwrap_or_default();
                        detail.values = jira::values(&text, &detail.meta);
                        // What Jira already has isn't yours to write.
                        if let Some(change) = app.edits.get_mut(&key) {
                            model::settle_detail(change, &detail);
                        }
                        // The issue still shows if Jira won't say where it can move.
                        detail.transitions = ways.map(|text| jira::transitions(&text)).unwrap_or_default();
                        for way in &detail.transitions {
                            app.board.note_status(&way.to, Some(way.category));
                        }
                        let authors: Vec<String> = detail.comments.iter().map(|comment| comment.author.avatar.clone()).collect();
                        app.load_images(authors);
                        app.board.learn([issue]);
                        model::prune(&mut app.edits, &app.board.issues);
                        app.details.insert(key.clone(), detail);
                        app.snap |= app.screen == Screen::Issue(key.clone());
                        app.relayout();
                    }
                    Err(e) => app.message = format!("Couldn't load {key}: {e}"),
                }
                app.draw();
            })
        });
    }

    /// Keeps `command` in your config, and does what the config then says.
    fn configure(&mut self, command: &str) {
        self.set_config(rc::keep(&self.rc, command));
    }

    /// Makes `text` your config, if it reads, and does what it says. Undo goes back to the one before.
    /// Returns whether it read.
    fn set_config(&mut self, text: String) -> bool {
        match read_rc(&text) {
            Ok(read) => {
                save_item(RC_KEY, &text);
                self.rc = text;
                self.apply(read, true);
                self.history.record(&(self.edits.clone(), self.rc.clone()));
                true
            }
            Err(e) => {
                self.message = e;
                false
            }
        }
    }

    /// Does what a config says. With `search`, views that changed are searched for again.
    fn apply(&mut self, (config, keymap): (rc::Rc, (Keymap, Keymap)), search: bool) {
        let searches = |views: &[rc::View]| views.iter().map(|view| (view.title.clone(), view.jql.clone())).collect::<Vec<_>>();
        let changed = searches(&config.views) != searches(&self.views) || config.proxy != self.proxy;
        // The same view stays showing, wherever its tab is now.
        let showing = self.view().map(|view| view.title.clone());
        self.keymap = keymap;
        self.standard = config.standard;
        self.views = config.views;
        self.tab = self.views.iter().position(|view| Some(&view.title) == showing.as_ref()).unwrap_or(self.tab).min(self.views.len().saturating_sub(1));
        if let Some(view) = self.view() {
            save_item(TAB_KEY, &view.title);
        }
        self.proxy = config.proxy;
        (self.theme_name, self.colors) = (config.theme, config.colors);
        self.retheme();
        (self.project, self.issue_type) = (config.project, config.issue_type);
        self.set_fonts(&config.font, &config.mono_font, config.font_size);
        self.label_buttons();
        self.relayout();
        self.reveal_tab();
        self.snap = true;
        if search && changed {
            self.refresh_all();
        }
    }

    /// Draws text in the config's fonts and at its size from here on. The page's own text follows through
    /// CSS variables.
    fn set_fonts(&mut self, font: &str, mono_font: &str, size: f64) {
        let (ui, mono) = render::set_families(font, mono_font);
        self.scale = size / rc::FONT_SIZE;
        let document = web_sys::window().unwrap().document().unwrap();
        let root: HtmlElement = document.document_element().unwrap().dyn_into().unwrap();
        for (name, value) in [("--ui-font", ui), ("--mono-font", mono), ("--scale", self.scale.to_string())] {
            let _ = root.style().set_property(name, &value);
        }
        self.measurer.clear();
        render::set_baseline(measure_baseline(&document));
        self.ctx.set_font(&render::css(render::MONO));
        self.char_w = self.ctx.measure_text("0").map_or(7.2, |m| m.width());
        self.resize();
    }

    fn resize(&mut self) {
        self.dpr = web_sys::window().unwrap().device_pixel_ratio();
        let (w, h) = (self.canvas.client_width() as f64, self.canvas.client_height() as f64);
        self.size = (w / self.scale, h / self.scale);
        self.canvas.set_width((w * self.dpr).round() as u32);
        self.canvas.set_height((h * self.dpr).round() as u32);
        self.snap = true;
        self.relayout();
        self.reveal_tab();
    }

    /// Draws on the next animation frame.
    fn draw(&mut self) {
        if !self.ticking {
            self.ticking = web_sys::window().unwrap().request_animation_frame(&self.tick).is_ok();
        }
    }

    /// Says which rows are live now: the cursor's, and the one under the mouse.
    fn keep_live(&mut self, now: f64) {
        let cursor = match &self.screen {
            _ if self.no_cursor => None,
            Screen::Main if self.on_strip => Some(LiveRow::Tab(self.tab)),
            Screen::Main if self.boarded() => Some(LiveRow::Card(self.board_at.0, self.board_at.1)),
            Screen::Main => Some(LiveRow::List(self.list_at.row)),
            Screen::Issue(_) => Some(LiveRow::Issue(self.at().row)),
        };
        let rows: Vec<LiveRow> = cursor.into_iter().chain(self.mouse_on).collect();
        self.live.keep(&rows, now);
        self.tab_live = self.live.since(now, |row| match row {
            LiveRow::Tab(tab) => Some(*tab),
            _ => None,
        });
    }

    /// The live rows that `pick` picks, each with how long it has been live.
    fn live_rows<T>(&self, pick: impl Fn(&LiveRow) -> Option<T>) -> Vec<(T, f64)> {
        self.live.since(js_sys::Date::now(), pick)
    }

    /// Takes on the colours the config names: its theme, with its own colours on top. The page's elements
    /// outside the canvas get the same ones.
    fn retheme(&mut self) {
        let named = modeline::theme::named(&self.theme_name, modeline::web::system_dark()).unwrap_or(render::LIGHT);
        self.theme = modeline::theme::with(named, &self.colors);
        modeline::web::apply_theme(&self.theme);
    }

    /// Steps the animation toward the layout and paints it. Schedules another frame until it settles.
    fn frame(&mut self) {
        self.ticking = false;
        let now = js_sys::Date::now();
        let dt = if std::mem::take(&mut self.snap) { f64::INFINITY } else { self.last_frame.map_or(16.0, |last| now - last) };
        let scroll = self.at().scroll;
        let moving = match &self.screen {
            // The board isn't eased: it's drawn where it is.
            Screen::Main if self.boarded() => false,
            Screen::Main => self.list_anim.step(&self.list_rows, scroll, dt),
            Screen::Issue(_) => self.issue_anim.step(&self.laid.rows, scroll, dt),
        };
        // A page that's loading keeps its bars moving, and what the mouse picked up shrinks into its pill.
        let shrinking = self.carry.as_ref().and_then(|carry| carry.since).is_some_and(|since| now - since < SHRINK_MS);
        // A tab held near an end of the tabs scrolls them that way.
        let pull = self.strip.pull();
        self.keep_live(now);
        self.paint();
        // Text that's going round a live row keeps the page drawing.
        let moving = moving || shrinking || pull || modeline::draw::take_looped() || self.waiting();
        self.last_frame = moving.then_some(now);
        if moving {
            self.draw();
        }
    }

    /// Whether the screen has something still to come from Jira: an issue's text, or the views for the first time.
    fn waiting(&self) -> bool {
        match &self.screen {
            Screen::Main => self.found().is_empty() && self.loading.contains(VIEWS),
            Screen::Issue(key) => !self.details.contains_key(key) && self.loading.contains(key),
        }
    }

    fn paint(&self) {
        // While typing a search, highlight what it would find.
        let query = if self.cmd.searching() { Some(self.cmd.value()) } else { self.search.clone().filter(|_| self.highlight) };
        let frame = Frame { theme: &self.theme, size: self.size, dpr: self.dpr * self.scale, char_w: self.char_w, query: query.as_deref().filter(|q| !q.is_empty()), left: 0.0 };
        let at = self.at();
        let visual = at.anchor.filter(|_| !self.on_board()).map(|_| match &self.screen {
            // In an issue a selection takes in the whole of the units it starts and ends in.
            Screen::Issue(_) if *at.range().end() < self.laid.rows.rows.len() => *self.laid.rows.unit(*at.range().start()).start()..=*self.laid.rows.unit(*at.range().end()).end(),
            _ => at.range(),
        });
        self.place_plan_buttons();
        self.fill_header();
        let now = js_sys::Date::now();
        let mut empty = None;
        match &self.screen {
            Screen::Main => {
                let target = self.drop_target();
                let carry = self.carry.as_ref().filter(|carry| carry.since.is_some());
                match self.boarded() {
                    _ if self.waiting() && self.boarded() => render::draw_board_skeleton(&self.ctx, &frame, now),
                    _ if self.waiting() => render::draw_list_skeleton(&self.ctx, &frame, now),
                    true => {
                        let scene = render::BoardScene {
                            live: self.live_rows(|row| match row {
                                LiveRow::Card(c, i) => Some((*c, *i)),
                                _ => None,
                            }),
                            columns: &self.columns,
                            keys: self.found(),
                            issues: &self.shown,
                            edits: &self.edits,
                            cursor: (!self.no_cursor && !self.on_strip).then_some(self.board_at),
                            hover_new: self.hover_new,
                            selected: self.selected_cards(),
                            scroll: self.board_scroll,
                            column_w: view::column_w(self.size.0, self.columns.len()),
                            images: &self.images,
                            dragged: carry.map_or(&[], |carry| &carry.cards),
                            target: target.and_then(|group| self.columns.iter().position(|column| column.group.key == group.key)),
                        };
                        render::draw_board(&self.ctx, &frame, &scene);
                    }
                    false => {
                        let heading = target.and_then(|group| self.list_titles.iter().position(|heading| heading.group.key == group.key));
                        let scene = render::ListScene {
                            live: self.live_rows(|row| match row {
                                LiveRow::List(row) => Some(*row),
                                _ => None,
                            }),
                            keys: self.found(),
                            issues: &self.shown,
                            edits: &self.edits,
                            rows: &self.list_anim.rows,
                            titles: &self.list_titles,
                            folded: &self.list_folds,
                            cursor: (!self.no_cursor && !self.on_strip).then_some(self.list_at.row),
                            visual: visual.clone(),
                            scroll: self.list_anim.scroll,
                            images: &self.images,
                            hover_arrow: self.hover_arrow,
                            dragged: carry.map_or(&[], |carry| &carry.rows),
                            target: heading.and_then(|g| view::group_rows(&self.list_rows.rows, g)),
                        };
                        render::draw_list(&self.ctx, &frame, &scene);
                    }
                }
                let jql = self.view().map_or("", |view| &view.jql);
                let tabs = modeline::tabs::Scene { labels: &self.tab_labels, tabs: &self.strip, current: self.tab, cursor: self.on_strip && !self.no_cursor, filter: jql, pieces: modeline::tabs::plain, drop: None, live: &self.tab_live };
                modeline::tabs::draw_tabs(&self.ctx, &frame, &tabs);
                if let Some(carry) = carry {
                    // It moves with the mouse, and shrinks quickly at first, then settles.
                    let moved = (carry.now.0 - carry.down.0, carry.now.1 - carry.down.1);
                    let since = carry.since.map_or(1.0, |since| ((now - since) / SHRINK_MS).min(1.0));
                    let from = [carry.from[0] + moved.0, carry.from[1] + moved.1, carry.from[2], carry.from[3]];
                    render::draw_drag(&self.ctx, &frame, &render::Drag { from, mouse: carry.now, shrunk: 1.0 - (1.0 - since).powi(3), label: &carry.label, count: carry.keys.len() });
                }
                if let Some(why) = self.failed.as_ref().filter(|_| self.board.issues.is_empty()) {
                    empty = Some(format!("{why}\nThe app reaches Jira through a small local proxy. apps/jira/README.md says how to start it."));
                } else if self.found().is_empty() && !self.loading.contains(VIEWS) {
                    empty = Some("This view found no issues. :config changes what it looks for.".to_string());
                }
            }
            Screen::Issue(key) => match self.shown.get(key) {
                Some(issue) => {
                    let detail = self.details.get(key);
                    let authors: Vec<(Person, String)> = detail.map(|detail| detail.comments.iter().map(|comment| (comment.author.clone(), comment.at.clone())).collect()).unwrap_or_default();
                    let none = BTreeSet::new();
                    let scene = render::IssueScene {
                        live: self.live_rows(|row| match row {
                            LiveRow::Issue(row) => Some(*row),
                            _ => None,
                        }),
                        issue,
                        change: self.edits.get(key),
                        detail,
                        ids: &self.board.fields,
                        authors: &authors,
                        comments: authors.len(),
                        rows: &self.issue_anim.rows,
                        lines: &self.laid.lines,
                        fade: &self.issue_anim.fade,
                        folds: self.issue_views.get(key).map_or(&none, |view| &view.folds),
                        cursor: (!self.no_cursor).then_some(at.row),
                        visual: visual.clone(),
                        scroll: self.issue_anim.scroll,
                        images: &self.images,
                        hover_arrow: self.hover_arrow,
                        hover: self.hover,
                        loading: detail.is_none() && self.loading.contains(key),
                    };
                    render::draw_issue(&self.ctx, &frame, &scene, now);
                }
                None if self.waiting() => render::draw_issue_skeleton(&self.ctx, &frame, now),
                None => render::blank(&self.ctx, &frame),
            },
        }
        let mut status = format!("{}{}", if visual.is_some() && !self.standard { "-- VISUAL --  " } else { "" }, self.typed.shown());
        if !self.message.is_empty() {
            if !status.is_empty() {
                status += "  ";
            }
            status += &self.message;
        }
        let plan = self.plan.as_ref().map(|plan| (plan.ops.as_slice(), plan.cursor));
        render::draw_overlay(&self.ctx, &frame, &render::Overlay { plan, status: &status, empty: empty.as_deref() });
    }
}

/// Every issue `jql` finds, a page at a time, up to a few pages. `first` is the call for the first page,
/// already on its way.
async fn search_all(proxy: &str, jql: &str, first: impl std::future::Future<Output = Result<String, String>>, ids: &model::FieldIds) -> Result<Vec<Issue>, String> {
    let (mut issues, mut next) = jira::found(&first.await?, ids)?;
    for _ in 1..jira::MAX_PAGES {
        let Some(token) = next else { break };
        let (more, after) = jira::found(&api::call(proxy, "POST", jira::SEARCH, Some(&jira::search_body(jql, Some(&token), ids))).await?, ids)?;
        issues.extend(more);
        next = after;
    }
    Ok(issues)
}

/// Makes the call `op` says.
async fn execute(proxy: &str, op: &Op) -> Result<Option<(String, String)>, String> {
    let call = |method: &'static str, path: String, body: String| async move { api::call(proxy, method, &path, Some(&body)).await.map(|_| None) };
    match op {
        // The one call with an answer to keep: the key Jira gave the issue, and its address.
        Op::Create { new, assignee, fields, .. } => {
            let made = api::call(proxy, "POST", jira::CREATE, Some(&jira::create_body(new, assignee, fields))).await?;
            jira::created(&made).map(Some)
        }
        Op::Fields { key, fields } => call("PUT", jira::edit_path(key), jira::fields_body(fields)?).await,
        Op::EditComment { key, id, body } => call("PUT", jira::comment_edit_path(key, id), jira::comment_edit_body(body)?).await,
        Op::DeleteComment { key, id } => api::call(proxy, "DELETE", &jira::comment_edit_path(key, id), None).await.map(|_| None),
        Op::Assign { key, to } => call("PUT", jira::assign_path(key), jira::assign_body(to)).await,
        Op::Comment { key, body } => call("POST", jira::comment_path(key), jira::comment_body(body)).await,
        Op::Sprint { key, to } => call("POST", jira::sprint_path(to), jira::sprint_body(key)).await,
        // A move is made by the transition that leads to the status, which Jira lists for the issue.
        Op::Transition { key, to } => {
            let ways = jira::transitions(&api::call(proxy, "GET", &jira::transitions_path(key), None).await?);
            let way = ways.iter().find(|way| way.to.eq_ignore_ascii_case(to)).ok_or(format!("nothing leads to {to} from where it stands"))?;
            call("POST", jira::transitions_path(key), jira::transition_body(&way.id)).await
        }
    }
}
