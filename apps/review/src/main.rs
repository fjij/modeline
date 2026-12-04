//! Imperative shell: keys and GitHub responses in, edits and canvas draws out.
//! Edits apply locally at once. Only `:w` talks to GitHub, and it shows you the plan first.

mod api;
mod attributes;
mod commands;
mod demo;
mod diff;
mod github;
mod keymap;
mod menu;
mod model;
mod owners;
mod rc;
mod render;
mod syntax;
mod tree;
mod view;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::RangeInclusive;

use modeline::jumps::Jumps;
use modeline::draw::Live;
use modeline::rows::{center, reveal, Cursor};
use modeline::tabs::{Strip, Tabs};
use modeline::web::{demo, install, listen, load_item, measure_baseline, move_data, open_url, save_item};
use modeline::page::Asking;
use modeline::{anim, markdown, page};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;
use web_sys::{
    CanvasRenderingContext2d, Event, EventTarget, HtmlCanvasElement, HtmlElement, HtmlImageElement,
    HtmlTextAreaElement, KeyboardEvent, MouseEvent, WheelEvent,
};

use github::API;
use commands::{Action, Scope, Takes};
use keymap::{Keymap, Mode};
use vimkeys::{Fed, History, Typed};
use model::{Draft, Edits, Folder, Inbox, Me, Op, Owned, Pr, Shelf, Spot, Transition, Verdict};
use render::{Frame, OpState, Theme};
use modeline::plan::Step;
use view::{InboxRow, Row, Rows, ITEM_H, LINE_H};

const TOKEN_KEY: &str = "review.token";
const TREE_W_KEY: &str = "review.tree_w";
const KEYMAP_KEY: &str = "review.keymap";
const STANDARD_KEYMAP_KEY: &str = "review.keymap.standard";
const KEYS_KEY: &str = "review.keys";
/// How tall the header above the canvas is.
const HEADER_H: f64 = 44.0;
/// How long a dragged row takes to shrink into the pill that follows the mouse.
const SHRINK_MS: f64 = 180.0;

const RC_KEY: &str = "review.rc";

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

/// Your config as saved. Before there was one, settings were saved each on their own: those become it.
fn load_rc() -> String {
    load_item(RC_KEY).unwrap_or_else(|| {
        let standard = load_item(KEYS_KEY).as_deref() == Some("standard");
        let keymap = load_item(if standard { STANDARD_KEYMAP_KEY } else { KEYMAP_KEY });
        let (activity, owned_only) = (load_item(ACTIVITY_KEY).as_deref() != Some("false"), load_item(OWNED_ONLY_KEY).as_deref() == Some("true"));
        rc::migrated(load_item(SECTIONS_KEY).as_deref(), keymap.as_deref(), standard, activity, owned_only)
    })
}
const EDITS_KEY: &str = "review.edits";
const INBOX_KEY: &str = "review.inbox";
const OWNED_ONLY_KEY: &str = "review.owned_only";
const ACTIVITY_KEY: &str = "review.activity";
const SECTIONS_KEY: &str = "review.sections";
const INBOX_FOLDS_KEY: &str = "review.inbox_folds";
/// The title of the section whose tab shows.
const TAB_KEY: &str = "review.tab";
const HIDDEN_KEY: &str = "review.hidden";
const SHELVES_KEY: &str = "review.shelves";
const DEALT_KEY: &str = "review.dealt";
const SEEN_KEY: &str = "review.seen";
/// What undo and redo step through: your edits, the PRs you've hidden, how you've arranged each section, and
/// what you've dealt with in each PR.
type Undoable = (Edits, BTreeSet<String>, BTreeMap<String, Shelf>, BTreeMap<String, view::Dealt>);

/// What `dd` cut last, for `p` to put back.
#[derive(Clone)]
enum Cut {
    Prs(Vec<String>),
    Folder(Folder),
}
/// How long a status message stays up.
const MESSAGE_MS: i32 = 3000;
/// How long to wait for the next key when a sequence is also a prefix of a longer one (vim's timeoutlen).
const SEQUENCE_TIMEOUT_MS: i32 = 1000;
/// Space kept between the cursor and the top or bottom of the screen.
const SCROLL_MARGIN: f64 = 3.0 * LINE_H;
/// Room left at the bottom for the status line.
const STATUS_H: f64 = 44.0;
/// How many PRs' stats one call asks for. Smaller calls, sent side by side, come back sooner than one big one.
const SUMMARY_CHUNK: usize = 20;
/// How many more lines of a file one press shows around the diff.
const MORE_LINES: u32 = 20;

#[derive(Clone, PartialEq)]
enum Screen {
    Inbox,
    Pr(String),
}

#[derive(Default)]
struct PrView {
    at: Cursor,
    folds: view::Folds,
    tree: TreeView,
    /// When you last looked at the PR before this time, as an ISO time. What others did since shows as new.
    since: Option<String>,
}

/// The file tree's folders you've collapsed, its cursor and how far it's scrolled.
#[derive(Default)]
struct TreeView {
    collapsed: BTreeSet<String>,
    row: usize,
    /// Where a selection in the tree started, as in the diff: it runs from there to `row`.
    anchor: Option<usize>,
    scroll: f64,
}

/// What a click in the PR view lands on.
enum Hit {
    /// A file header, or a folded comment box: a double click folds or unfolds it.
    Fold(usize),
    /// A file header's fold arrow: one click folds or unfolds it.
    Arrow(usize),
    /// A <details> summary: a click opens or closes it.
    Details(usize),
    /// A hunk's header, or the row after a file's last hunk: a click shows more of the file there.
    Expand(usize),
    Link(usize, String),
    Image(usize),
    /// Anything else: a click selects it, a drag selects rows.
    Row(usize),
}

/// An image zoomed to fill the screen, or zooming in or back out.
struct Zoom {
    url: String,
    /// Where it sits in its comment, on screen.
    from: anim::Rect,
    /// When it started zooming in, or out when `closing`.
    started: f64,
    closing: bool,
    /// How far in it is, from 0 to 1.
    t: f64,
}

/// A draft comment open in the editor, or your review's message when `draft` is None.
struct Composing {
    key: String,
    draft: Option<Draft>,
    /// The draft it edits, if it isn't new.
    replaces: Option<usize>,
    /// The lines of a comment it edits in place, not a draft or your review's message.
    inline: Option<Inline>,
}

/// The description or a comment of yours, being edited where it is.
#[derive(Clone)]
struct Inline {
    /// The comment's box, by its first row, and the first and last of the box's lines the editor stands in
    /// for. For a comment with no words yet, when `new`, both are the author's line it goes under.
    first: Row,
    lines: (usize, usize),
    new: bool,
    /// The comment as GitHub has it.
    written: model::Written,
    /// Where in the text the cursor's line is, for the caret to start there.
    line: Option<(u32, u32)>,
    /// How far down the screen the cursor's line was, for the caret's line to open there.
    y: f64,
    /// For a comment that was folded: how far the PR was scrolled, to go back to once it's folded again.
    refold: Option<f64>,
}

/// Where the editor's caret starts.
#[derive(Clone, Copy, PartialEq)]
enum Caret {
    Start,
    End,
    /// All of the text selected, to type over.
    All,
}

/// The `:w` plan and how each call is going.
type Plan = modeline::plan::Plan<Op>;

struct App {
    canvas: HtmlCanvasElement,
    ctx: CanvasRenderingContext2d,
    /// Measures markdown text, on a canvas of its own.
    measurer: render::Measurer,
    editor: HtmlTextAreaElement,
    /// Marks the line the editor's caret is on, and wraps text as the editor does, to measure it.
    editor_line: HtmlElement,
    editor_mirror: HtmlElement,
    cmd: page::CommandLine,
    /// Files' lines at their PR's head, by "key:path", fetched to show more around the diff.
    contents: HashMap<String, Vec<String>>,
    /// The inbox's sections, and each group's heading as laid out.
    sections: Vec<rc::Section>,
    inbox_titles: Vec<view::Heading>,
    /// The titles of the inbox groups folded to their headings.
    inbox_folds: BTreeSet<String>,
    /// The PRs left out of search sections, and whether a section lists them anyway.
    hidden: BTreeSet<String>,
    show_hidden: bool,
    /// How you've arranged each search section's PRs, by its title.
    shelves: BTreeMap<String, Shelf>,
    register: Option<Cut>,
    /// The files, threads and comments you've dealt with, by PR. Only this browser knows.
    dealt: BTreeMap<String, view::Dealt>,
    /// When you last looked at each PR, as an ISO time.
    seen: BTreeMap<String, String>,
    /// Your config, as text.
    rc: String,
    /// Whether PR timelines show events besides comments and reviews, like commits and labels.
    activity: bool,
    /// Whether PRs show the file tree, and whether it has the keyboard.
    tree_shown: bool,
    tree_focus: bool,
    /// The last search, and whether to highlight its matches, like vim's hlsearch.
    search: Option<String>,
    highlight: bool,
    /// The right-click menu, whose items are actions.
    menu: page::Menu<Action>,
    /// People and teams GitHub found for a word typed after :request, and that word.
    people: (String, Vec<(String, String)>),
    /// The panel that edits the config.
    panel: page::Panel,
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
    token: Option<String>,
    /// What keys do in the inbox, and in a PR.
    keymap: (Keymap, Keymap),
    /// The keys typed so far of an unfinished sequence, and the count typed before it.
    typed: Typed,
    inbox: Inbox,
    /// How many files of each PR you own.
    owned: HashMap<String, Owned>,
    /// The code owners each PR needs approvals from.
    needs: HashMap<String, Vec<owners::Need>>,
    /// Whether inbox stats count only the files you own.
    owned_only: bool,
    prs: HashMap<String, Pr>,
    /// What's being fetched: "inbox", or PR keys.
    loading: BTreeSet<String>,
    /// What an inbox refresh is doing now, and how far along it is, from 0 to 1.
    progress: Option<(String, f64)>,
    progress_bar: HtmlElement,
    edits: Edits,
    history: History<Undoable>,
    screen: Screen,
    inbox_at: Cursor,
    inbox_rows: Rows<InboxRow>,
    pr_views: HashMap<String, PrView>,
    /// Places big moves left from: screen and row.
    jumps: Jumps<(Screen, usize)>,
    /// Rows of the open PR.
    pr_rows: Rows<Row>,
    composing: Option<Composing>,
    editor_lines: usize,
    plan: Option<Plan>,
    message: String,
    /// The message the clear timer was started for, so a new message restarts it.
    timed_message: String,
    message_timer: Option<i32>,
    /// Timer callback that clears the message.
    clear_message: js_sys::Function,
    /// What's drawn of each screen, part way through an animation.
    inbox_anim: anim::Anim<InboxRow>,
    pr_anim: anim::Anim<Row>,
    /// Runs `frame`, from requestAnimationFrame.
    tick: js_sys::Function,
    ticking: bool,
    /// When the last frame ran, while animating.
    last_frame: Option<f64>,
    /// Jump straight to the layout next frame, e.g. after switching screens.
    snap: bool,
    /// The row a mouse drag started on, while the button is down.
    drag: Option<usize>,
    /// In the inbox, where the dragged row would land: above this row, or below it.
    drop: Option<(usize, bool)>,
    /// In the inbox, where the mouse went down and where it is now, top to bottom.
    drag_y: Option<(f64, f64)>,
    /// Where the mouse is across the page while it drags a row, and when the row began to move.
    drag_x: f64,
    drag_since: Option<f64>,
    /// The rows that are live, where text too long for its room goes round: the cursor's and the one under
    /// the mouse, which is kept here too. And the live tabs, as the strip's drawing wants them.
    live: Live<LiveRow>,
    mouse_on: Option<LiveRow>,
    tab_live: Vec<(usize, f64)>,
    /// Whether keys are the standard ones, not vim's.
    standard: bool,
    /// Whether nothing is selected: no cursor shows until a key or a click puts it somewhere.
    no_cursor: bool,
    /// Where the editor's caret starts when it next opens.
    caret: Caret,
    /// PRs fetched before the last refresh, to fetch again when they're next shown.
    stale: BTreeSet<String>,
    /// The hint the canvas shows for what's under the mouse.
    hint: String,
    /// The row whose fold arrow the mouse is over.
    hover_arrow: Option<usize>,
    /// How wide the file tree is, and whether the line beside it is being dragged to change that.
    tree_width: f64,
    resizing: bool,
    /// Whether the inbox shows one section at a time, picked from tabs; which one; and the tab under the mouse.
    tabs: bool,
    inbox_tab: usize,
    /// Each tab's title and count, the strip they're on, and the tab a dragged row is over.
    tab_labels: Vec<(String, usize)>,
    strip: Tabs,
    drop_tab: Option<usize>,
    /// The title of the showing tab, as last saved.
    tab_saved: Option<String>,
    /// Where the cursor was in each section when its tab last showed, by the section's title: its row, how
    /// far the rows were scrolled, and what the row was.
    tabs_at: HashMap<String, (usize, f64, Option<RowName>)>,
    /// What else under the mouse a click would act on in a PR: see `PrScene::hover`. And the tree's folder.
    hover: Option<(usize, [f64; 4])>,
    hover_tree: Option<usize>,
    /// What the mouse last pressed: whether in the file tree, and which row. And whether that press was the
    /// second of a double click, which opens what it's on once the button is let go.
    pressed: Option<(bool, usize)>,
    opening: bool,
    /// The header above the canvas, with what it shows now, and the plan's buttons.
    header: page::Header,
    /// Profile pictures and comment images by URL, loaded once each.
    images: HashMap<String, HtmlImageElement>,
    /// Image onload callback that redraws.
    redraw: js_sys::Function,
    zoom: Option<Zoom>,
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
                app.time_message();
            }
        }
    });
}

fn main() {
    console_error_panic_hook::set_once();
    let window = web_sys::window().unwrap();
    let document = window.document().unwrap();
    page::mount(&document, include_str!("../mark.svg"));
    let element = |id: &str| document.get_element_by_id(id).unwrap();
    let canvas: HtmlCanvasElement = element("view").dyn_into().unwrap();
    let editor: HtmlTextAreaElement = element("editor").dyn_into().unwrap();
    let cmd = page::CommandLine::new(&document);
    let menu: HtmlElement = element("menu").dyn_into().unwrap();
    let header = page::Header::new(&document);
    let editor_line: HtmlElement = element("editor-line").dyn_into().unwrap();
    let editor_mirror: HtmlElement = element("editor-mirror").dyn_into().unwrap();
    let ctx: CanvasRenderingContext2d = canvas.get_context("2d").unwrap().unwrap().dyn_into().unwrap();
    let measuring: HtmlCanvasElement = document.create_element("canvas").unwrap().dyn_into().unwrap();
    let measurer = render::Measurer::new(measuring.get_context("2d").unwrap().unwrap().dyn_into().unwrap());
    render::set_baseline(measure_baseline(&document));
    ctx.set_font(render::MONO);
    let char_w = ctx.measure_text("0").map_or(7.2, |m| m.width());

    listen(&canvas, "mousedown", |e: MouseEvent| with_app(|app| app.click(&e)));
    // Text going round under the mouse stops once the mouse is off the page.
    listen(&canvas, "mouseleave", |_: MouseEvent| {
        with_app(|app| {
            app.mouse_on = None;
            app.draw();
        })
    });
    listen(&header.bar, "mousedown", |e: MouseEvent| with_app(|app| app.press_button(&e)));
    listen(&element("keymap-foot"), "click", |e: MouseEvent| with_app(|app| app.ask_config(page::Panel::button(&e))));
    listen(&header.plan_buttons, "mousedown", |e: MouseEvent| with_app(|app| app.press_button(&e)));
    listen(&canvas, "contextmenu", |e: MouseEvent| with_app(|app| app.open_menu(&e)));
    listen(&menu, "mousedown", |e: MouseEvent| with_app(|app| app.pick_menu(&e)));
    listen(&menu, "contextmenu", |e: MouseEvent| e.prevent_default());
    listen(&canvas, "mousemove", |e: MouseEvent| with_app(|app| app.mouse_move(&e)));
    listen(&window, "mouseup", |_: MouseEvent| with_app(|app| app.mouse_up()));
    // The editor sits over the canvas, and scrolls the page under it like the canvas does.
    for under in [canvas.as_ref() as &EventTarget, editor.as_ref(), editor_line.as_ref()] {
        listen(under, "wheel", |e: WheelEvent| with_app(|app| app.wheel(&e)));
    }
    listen(&window, "popstate", |_: Event| with_app(|app| app.follow_url()));
    listen(&editor, "keydown", |e: KeyboardEvent| with_app(|app| app.editor_key(&e)));
    listen(&editor, "input", |_: Event| with_app(|app| app.editor_input()));
    listen(&editor, "keyup", |_: Event| {
        with_app(|app| {
            app.reveal_caret();
            app.draw();
        })
    });
    listen(&editor, "wheel", |e: WheelEvent| with_app(|app| app.wheel(&e)));
    listen(&editor, "blur", |_: Event| {
        with_app(|app| {
            app.commit_compose();
            app.draw();
        })
    });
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
    let panel = page::Panel::new(&document);
    listen(&panel.text, "keydown", |e: KeyboardEvent| with_app(|app| app.ask_config(page::Panel::key(&e))));
    listen(&panel.text, "input", |_: Event| with_app(|app| app.panel.paint(&rc::paint)));
    listen(&panel.text, "scroll", |_: Event| with_app(|app| app.panel.scroll()));
    listen(&editor, "mouseup", |_: Event| with_app(|app| app.draw()));
    listen(&window, "keydown", |e: KeyboardEvent| with_app(|app| app.key(&e)));
    listen(&window, "resize", |_: Event| {
        with_app(|app| {
            app.resize();
            app.draw();
        })
    });

    let timeout = Closure::<dyn FnMut()>::new(|| with_app(App::sequence_timeout));
    let timeout_fn = timeout.as_ref().unchecked_ref::<js_sys::Function>().clone();
    timeout.forget();
    let clear_message = Closure::<dyn FnMut()>::new(|| {
        with_app(|app| {
            app.message.clear();
            app.draw();
        })
    });
    let clear_message_fn = clear_message.as_ref().unchecked_ref::<js_sys::Function>().clone();
    clear_message.forget();
    let tick = Closure::<dyn FnMut()>::new(|| with_app(App::frame));
    let tick_fn = tick.as_ref().unchecked_ref::<js_sys::Function>().clone();
    tick.forget();
    let redraw = Closure::<dyn FnMut()>::new(|| with_app(|app| app.image_loaded()));
    let redraw_fn = redraw.as_ref().unchecked_ref::<js_sys::Function>().clone();
    redraw.forget();

    let text = load_rc();
    // A config that no longer reads gives way to the usual one, and stays saved to be fixed.
    let (config, keymap) = read_rc(&text).unwrap_or_else(|_| read_rc(rc::DEFAULT).unwrap());
    let standard = config.standard;
    let fonts = (config.font.clone(), config.mono_font.clone(), config.font_size);
    let edits: Edits = load_item(EDITS_KEY).and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default();
    let hidden: BTreeSet<String> = load_item(HIDDEN_KEY).and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default();
    let shelves: BTreeMap<String, Shelf> = load_item(SHELVES_KEY).and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default();
    let inbox: Inbox = load_item(INBOX_KEY).and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default();
    let dealt: BTreeMap<String, view::Dealt> = load_item(DEALT_KEY).and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default();
    let inbox_tab = load_item(TAB_KEY).and_then(|title| config.sections.iter().position(|section| section.title == title)).unwrap_or(0);
    let mut app = App {
        canvas,
        ctx,
        measurer,
        editor,
        cmd,
        contents: HashMap::new(),
        activity: config.activity,
        sections: config.sections,
        inbox_titles: Vec::new(),
        inbox_folds: load_item(INBOX_FOLDS_KEY).and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default(),
        hidden: hidden.clone(),
        show_hidden: false,
        shelves: shelves.clone(),
        register: None,
        dealt: dealt.clone(),
        seen: load_item(SEEN_KEY).and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default(),
        rc: text,
        tree_shown: config.tree,
        tree_focus: false,
        search: None,
        highlight: false,
        menu: page::Menu::new(menu.clone()),
        people: (String::new(), Vec::new()),
        panel,
        editor_line,
        editor_mirror,
        timeout: timeout_fn,
        timeout_id: None,
        theme: render::LIGHT,
        theme_name: config.theme.clone(),
        colors: config.colors.clone(),
        char_w,
        size: (0.0, 0.0),
        dpr: 1.0,
        scale: 1.0,
        // A demo asks for no token: nothing it sends leaves the page.
        token: load_item(TOKEN_KEY).filter(|t| !t.is_empty()).or_else(|| demo().then(|| "demo".to_string())),
        keymap,
        typed: Typed::default(),
        inbox,
        owned: HashMap::new(),
        needs: HashMap::new(),
        owned_only: config.owned_only,
        prs: HashMap::new(),
        loading: BTreeSet::new(),
        progress: None,
        progress_bar: element("progress").dyn_into().unwrap(),
        history: History::new((edits.clone(), hidden, shelves, dealt)),
        edits,
        screen: Screen::Inbox,
        inbox_at: Cursor::default(),
        inbox_rows: Rows::default(),
        pr_views: HashMap::new(),
        jumps: Jumps::default(),
        pr_rows: Rows::default(),
        composing: None,
        editor_lines: 1,
        plan: None,
        message: if demo() { "A demo with made-up PRs. Nothing you write is sent anywhere.".into() } else { String::new() },
        timed_message: String::new(),
        message_timer: None,
        clear_message: clear_message_fn,
        inbox_anim: anim::Anim::default(),
        pr_anim: anim::Anim::default(),
        tick: tick_fn,
        ticking: false,
        last_frame: None,
        snap: true,
        drag: None,
        drop: None,
        drag_y: None,
        drag_x: 0.0,
        drag_since: None,
        live: Live::default(),
        mouse_on: None,
        tab_live: Vec::new(),
        standard,
        // With standard keys, nothing is selected until you pick something.
        no_cursor: standard,
        caret: Caret::End,
        stale: BTreeSet::new(),
        hover_arrow: None,
        tree_width: load_item(TREE_W_KEY).and_then(|w| w.parse().ok()).unwrap_or(render::TREE_W),
        resizing: false,
        tabs: config.tabs,
        inbox_tab,
        tab_labels: Vec::new(),
        strip: Tabs::default(),
        drop_tab: None,
        tab_saved: load_item(TAB_KEY),
        tabs_at: HashMap::new(),
        hover: None,
        hover_tree: None,
        pressed: None,
        opening: false,
        hint: String::new(),
        header,
        images: HashMap::new(),
        redraw: redraw_fn,
        zoom: None,
    };
    app.set_fonts(&fonts.0, &fonts.1, fonts.2);
    app.inbox_changed();
    app.label_buttons();
    app.draw();
    APP.with(|a| *a.borrow_mut() = Some(app));
    with_app(App::refresh);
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

/// A row whose text can go round while the cursor or the mouse is on it: a row of the inbox or of a PR, a
/// node of a PR's file tree, or a tab of the inbox.
#[derive(Clone, Copy, Debug, PartialEq)]
enum LiveRow {
    Inbox(usize),
    Pr(usize),
    Tree(usize),
    Tab(usize),
}

/// What an inbox row is, to find it again once the rows have changed: whether it's a heading, and its
/// heading's title or its notification's id.
type RowName = (bool, String);

/// How far down the page the inbox's rows start: under the tabs, when there are any.
fn inbox_top(tabs: bool) -> f64 {
    view::TOP_H + if tabs { view::TABS_H } else { 0.0 }
}

/// The PR the page's URL names after its #, in the shape of GitHub's path: #owner/repo/pull/12.
fn url_pr() -> Option<String> {
    let hash = web_sys::window()?.location().hash().ok()?;
    model::parse_pr(&format!("github.com/{}", hash.trim_start_matches('#')))
}

impl App {
    fn at(&self) -> &Cursor {
        match &self.screen {
            Screen::Pr(key) if self.pr_views.contains_key(key) => &self.pr_views[key].at,
            _ => &self.inbox_at,
        }
    }

    fn mode(&self) -> Mode {
        // The file tree has its own selection while it has the keyboard.
        let tree = match &self.screen {
            Screen::Pr(key) if self.tree_focus => self.pr_views.get(key).map(|view| view.tree.anchor.is_some()),
            _ => None,
        };
        if tree.unwrap_or(self.at().anchor.is_some()) {
            Mode::Visual
        } else {
            Mode::Normal
        }
    }

    fn key(&mut self, e: &KeyboardEvent) {
        self.close_menu();
        let Some(key) = keymap::event_key(&e.key(), e.ctrl_key(), e.alt_key(), e.meta_key(), e.shift_key()) else {
            return;
        };
        // The plan asks a yes or no question, so y and n answer it whatever they're bound to.
        let answer = match (key.as_str(), &self.plan) {
            ("y", Some(plan)) if !plan.started => Some(Action::Write),
            ("n", Some(_)) => Some(Action::Back),
            _ => None,
        };
        if self.zoom.is_some() {
            e.prevent_default();
            self.zoom_out();
        } else if let Some(action) = answer {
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
            let keymap = if self.screen == Screen::Inbox { &self.keymap.0 } else { &self.keymap.1 };
            match self.typed.feed(keymap, self.mode(), &key) {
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
        let keymap = if self.screen == Screen::Inbox { &self.keymap.0 } else { &self.keymap.1 };
        if let Some((action, count)) = self.typed.timeout(keymap, self.mode()) {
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

    fn run(&mut self, action: Action, count: Option<usize>) {
        if self.plan.is_some() {
            return self.run_plan(action, count);
        }
        // A command that needs text asks for it on the command line. The others that aren't about the
        // cursor's row run the same from anywhere.
        let command = commands::of(action);
        // A change of title starts from the title there is.
        if let Some(title) = self.focused_pr().filter(|_| action == Action::Retitle).and_then(|key| Some(self.prs.get(&key)?.title.clone())) {
            return self.open_cmd(&format!("{} {title}", command.name));
        }
        match command.takes {
            Takes::Count => {}
            Takes::Asks => return self.open_cmd(&format!("{} ", command.name)),
            Takes::Nothing | Takes::Text => return self.say(action, ""),
        }
        // The keys that edit differ only in where the caret starts.
        let (action, caret) = match action {
            Action::Insert => (Action::Comment, Caret::End),
            Action::InsertStart => (Action::Comment, Caret::Start),
            Action::Change => (Action::Comment, Caret::All),
            action => (action, Caret::End),
        };
        self.caret = caret;
        // With nothing selected, a key that moves brings the cursor back, and one that acts on the cursor's
        // row only shows where it is. Keys that need no row just run.
        if self.no_cursor {
            use Action::*;
            let rowless = matches!(action, Command | Help | Undo | Redo | Write | Back | Deselect | Center | JumpBack | JumpForward);
            let acts = matches!(action, Open | Done | Comment | Yank | Paste | PasteAbove | Fold | FoldOpen | FoldClose | Browse | Visual);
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
        let moving = matches!(action, Action::Down | Action::Up | Action::Top | Action::Bottom | Action::HalfDown | Action::HalfUp | Action::PageDown | Action::PageUp);
        // The file tree's selection is its own: where it started, and the tree's cursor.
        let (anchor, row) = match self.screen.clone() {
            Screen::Pr(key) if self.pr_views.contains_key(&key) && self.tree_focus => {
                let tree = &mut self.pr_views.get_mut(&key).unwrap().tree;
                (&mut tree.anchor, tree.row)
            }
            Screen::Pr(key) if self.pr_views.contains_key(&key) => {
                let at = &mut self.pr_views.get_mut(&key).unwrap().at;
                (&mut at.anchor, at.row)
            }
            _ => (&mut self.inbox_at.anchor, self.inbox_at.row),
        };
        if selecting {
            *anchor = anchor.or(Some(row));
        } else if self.standard && moving {
            *anchor = None;
        }
        let here = (self.screen.clone(), self.at().row);
        self.run_action(action, count);
        // A big move goes in the jump list, if it went anywhere.
        // Open and back count only when they change screens, not when Enter opens a comment.
        let switched = matches!(action, Action::Open | Action::Back) && self.screen != here.0;
        let jumped = switched
            || matches!(
                action,
                Action::Top
                | Action::Bottom
                | Action::NextFile
                | Action::PrevFile
                | Action::NextHunk
                | Action::PrevHunk
                | Action::NextOwned
                | Action::PrevOwned
                | Action::NextThread
                | Action::PrevThread
                | Action::NextTodo
                | Action::PrevTodo
                | Action::NextNew
                | Action::PrevNew
                | Action::NextObject
                | Action::PrevObject
                | Action::SearchNext
                | Action::SearchPrev
            );
        if jumped && (self.screen.clone(), self.at().row) != here {
            self.jumps.record(here);
        }
    }

    fn run_action(&mut self, action: Action, count: Option<usize>) {
        let n = count.unwrap_or(1);
        match action {
            Action::JumpBack => {
                for _ in 0..n {
                    let here = (self.screen.clone(), self.at().row);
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
            Action::PanelLeft => self.focus_tree(true),
            Action::PanelRight => self.focus_tree(false),
            Action::Center => {
                let view_h = self.size.1 - STATUS_H;
                match self.screen.clone() {
                    Screen::Inbox => center(&self.inbox_rows, &mut self.inbox_at, inbox_top(self.tabs), view_h),
                    Screen::Pr(key) => {
                        let at = &mut self.pr_views.entry(key).or_default().at;
                        center(&self.pr_rows, at, 0.0, view_h);
                    }
                }
            }
            Action::Command => self.open_cmd(""),
            Action::Help => self.open_help(),
            Action::Install if !install() => self.message = "This browser has no install to offer".into(),
            Action::Install => {}
            Action::Export => move_data("exportData", "review"),
            Action::Import => move_data("importData", "review"),
            Action::Search => self.open_search(),
            Action::SearchNext => self.find(true, n),
            Action::SearchPrev => self.find(false, n),
            Action::Yank if self.tree_focus => {
                if let Screen::Pr(key) = self.screen.clone() {
                    self.yank_tree(&key);
                }
            }
            Action::Yank => self.yank(n),
            Action::Write => self.open_plan(),
            Action::Undo => (0..n).for_each(|_| self.time_travel(History::undo)),
            Action::Redo => (0..n).for_each(|_| self.time_travel(History::redo)),
            Action::Back => self.show(Screen::Inbox),
            Action::NextTab | Action::PrevTab if self.tabs && self.screen == Screen::Inbox => {
                let (tabs, step) = (self.tab_labels.len().max(1), count.unwrap_or(1) % self.tab_labels.len().max(1));
                self.show_tab((self.inbox_tab + if action == Action::NextTab { step } else { tabs - step }) % tabs);
            }
            Action::TabLeft | Action::TabRight if self.tabs && self.screen == Screen::Inbox => self.move_section(self.inbox_tab, count.unwrap_or(1) as isize * if action == Action::TabLeft { -1 } else { 1 }),
            Action::EditSection if self.tabs && self.screen == Screen::Inbox => self.edit_section(),
            Action::NextTab | Action::PrevTab | Action::TabLeft | Action::TabRight | Action::EditSection => self.message = "Turn tabs on with :tabs".into(),
            // In the file tree, Esc drops a selection, or with none goes back to the diff.
            Action::Deselect if self.tree_focus => {
                let anchor = match &self.screen {
                    Screen::Pr(key) => self.pr_views.get_mut(key).and_then(|view| view.tree.anchor.take()),
                    Screen::Inbox => None,
                };
                self.tree_focus = anchor.is_some();
                self.sync_tree();
            }
            // Each press clears one thing: visual mode, then search highlights, then the message.
            Action::Deselect => {
                let anchor = match &self.screen {
                    Screen::Inbox => &mut self.inbox_at.anchor,
                    Screen::Pr(key) => &mut self.pr_views.entry(key.clone()).or_default().at.anchor,
                };
                if anchor.take().is_none() && !std::mem::take(&mut self.highlight) {
                    self.message.clear();
                }
            }
            _ => match self.screen.clone() {
                Screen::Inbox => self.run_inbox(action, count),
                Screen::Pr(key) => self.run_pr(&key, action, count),
            },
        }
    }

    fn run_inbox(&mut self, action: Action, count: Option<usize>) {
        let any = |_: InboxRow| true;
        let cursor = self.inbox_at.row;
        if let Some(next) = view::motion(&self.inbox_rows, cursor, action, count, self.size.1, &any) {
            return self.move_inbox(next);
        }
        let heading = |r: InboxRow| matches!(r, InboxRow::Group(_));
        if matches!(action, Action::NextObject | Action::PrevObject) {
            let forward = action == Action::NextObject;
            let next = (0..count.unwrap_or(1)).fold(cursor, |c, _| view::find(&self.inbox_rows.rows, c, forward, heading).unwrap_or(c));
            return self.move_inbox(next);
        }
        if action == Action::Visual {
            self.inbox_at.anchor = self.inbox_at.anchor.xor(Some(cursor));
            return;
        }
        let on_heading = self.inbox_rows.rows.get(cursor).copied().is_some_and(heading);
        if matches!(action, Action::Fold | Action::FoldOpen | Action::FoldClose | Action::FoldAll | Action::UnfoldAll) || (on_heading && action == Action::Open) {
            return self.fold_inbox(action);
        }
        match action {
            Action::Paste | Action::PasteAbove => return self.paste(action == Action::PasteAbove),
            // On a folder's heading, change its name.
            Action::Comment => match self.place(cursor) {
                Some((_, Some(folder), None)) => return self.open_cmd(&format!("rename {folder}")),
                _ => return,
            },
            _ => {}
        }
        if let (Action::Done, None, Some((section, Some(folder), None))) = (action, self.inbox_at.anchor, self.place(cursor)) {
            return self.cut_folder(&section, &folder);
        }
        let Some(note) = self.notification_at(cursor).cloned() else { return };
        match action {
            Action::Open => match note.key() {
                Some(key) => self.open_pr(key),
                None => open_url(&note.url),
            },
            Action::Browse => open_url(&note.url),
            Action::Done => {
                // A count marks that many rows from the cursor, like 3dd.
                let range = match self.inbox_at.anchor {
                    Some(_) => self.inbox_at.range(),
                    None => {
                        let end = view::motion(&self.inbox_rows, cursor, Action::Down, Some(count.unwrap_or(1) - 1), 0.0, &any);
                        cursor..=end.unwrap_or(cursor)
                    }
                };
                // Notifications are marked done; PRs a search found are cut, which hides them, or shown again.
                let rows: Vec<&model::Notification> = range.clone().filter_map(|i| self.notification_at(i)).collect();
                let cut = |n: &&&model::Notification| !n.is_notification() || n.key().is_some_and(|key| self.hidden.contains(&key));
                let ids: Vec<String> = rows.iter().filter(|n| !cut(n)).map(|n| n.id.clone()).collect();
                let mut keys: Vec<String> = rows.iter().filter(cut).filter_map(|n| n.key()).collect();
                keys.dedup();
                if ids.is_empty() && keys.is_empty() {
                    return;
                }
                // Like deleting a line, the cursor moves on to the next one, which hidden rows no longer sit above.
                let next = view::find(&self.inbox_rows.rows, *range.end(), true, any).and_then(|i| self.notification_at(i)).map(|n| n.id.clone());
                if !ids.is_empty() {
                    self.edits.toggle_done(&ids);
                }
                if !keys.is_empty() {
                    self.toggle_hidden(&keys);
                }
                self.inbox_at.anchor = None;
                self.changed();
                let rows = &self.inbox_rows.rows;
                let next = rows.iter().position(|r| matches!(r, InboxRow::Item(n) if Some(&self.inbox.notifications[*n].id) == next.as_ref()));
                self.move_inbox(next.unwrap_or(*range.start()).min(rows.len().saturating_sub(1)));
            }
            _ => {}
        }
    }

    /// Folds or unfolds the group the cursor is in, or every group. The cursor stays on what it was on, or moves
    /// to its group's heading when that's folded away.
    fn fold_inbox(&mut self, action: Action) {
        let rows = &self.inbox_rows.rows;
        let Some(&was) = rows.get(self.inbox_at.row) else { return };
        let over = view::headings_over(rows, &self.inbox_titles, self.inbox_at.row, self.top_heading());
        // A heading folds itself; anything else folds the group it's in.
        let group = match was {
            InboxRow::Group(g) => Some(g),
            InboxRow::Item(_) => over.first().copied(),
        };
        let Some(group) = group else { return };
        // As tabs, sections don't fold: the one that shows is open.
        let folds = |heading: &view::Heading| !self.tabs || heading.depth > 0;
        if !folds(&self.inbox_titles[group]) && !matches!(action, Action::FoldAll | Action::UnfoldAll) {
            return;
        }
        let title = self.inbox_titles[group].title.clone();
        match action {
            Action::FoldAll => self.inbox_folds = self.inbox_titles.iter().filter(|h| folds(h)).map(|h| h.title.clone()).collect(),
            Action::UnfoldAll => self.inbox_folds.clear(),
            Action::FoldOpen => _ = self.inbox_folds.remove(&title),
            Action::FoldClose => _ = self.inbox_folds.insert(title),
            _ if !self.inbox_folds.remove(&title) => _ = self.inbox_folds.insert(title),
            _ => {}
        }
        if let Ok(json) = serde_json::to_string(&self.inbox_folds) {
            save_item(INBOX_FOLDS_KEY, &json);
        }
        self.inbox_at.anchor = None;
        self.layout_inbox();
        let rows = &self.inbox_rows.rows;
        let row = std::iter::once(was).chain(over.iter().map(|&g| InboxRow::Group(g))).find_map(|r| rows.iter().position(|&x| x == r));
        self.move_inbox(row.unwrap_or(0));
    }

    /// Cuts all of the PRs `keys`, which hides them, or if they all are hidden already, shows them again.
    fn toggle_hidden(&mut self, keys: &[String]) {
        if keys.iter().all(|key| self.hidden.contains(key)) {
            keys.iter().for_each(|key| _ = self.hidden.remove(key));
        } else {
            self.hidden.extend(keys.iter().cloned());
            self.shelves.values_mut().for_each(|shelf| shelf.remove(keys));
            self.register = Some(Cut::Prs(keys.to_vec()));
        }
        self.layout_inbox();
    }

    /// Whether PR `key` can make the change `to` from where it stands, as far as is known.
    fn allows(&self, key: &str, to: Transition) -> bool {
        let loaded = self.prs.get(key).and_then(|pr| pr.status.clone());
        let listed = self.inbox.summaries.get(key).map(|s| s.status());
        loaded.or(listed).is_none_or(|status| status.allows(to))
    }

    /// Whether writing `edits` takes the PR in row `note` out of the search that found it.
    fn leaves(&self, note: &model::Notification, edits: &Edits) -> bool {
        let Some(rc::Source::Search(search)) = note.section.and_then(|s| self.sections.get(s)).map(|s| &s.source) else { return false };
        let Some(key) = note.key() else { return false };
        let unrequested = edits.requests.get(&key).map(|r| r.remove.clone()).unwrap_or_default();
        model::leaves(search, edits.reviews.contains_key(&key), &unrequested, edits.transitions.get(&key).copied(), &self.inbox.me)
    }

    /// Where inbox row `i` sits, if it's in a search section: the section's title, the name of the folder
    /// it's in or is the heading of, and its PR.
    fn place(&self, i: usize) -> Option<(String, Option<String>, Option<String>)> {
        let rows = &self.inbox_rows.rows;
        let Some(&row) = rows.get(i) else {
            // As tabs, a search section with nothing in it has no rows, and is still a place.
            let section = self.sections.get(self.only()?).filter(|s| rows.is_empty() && matches!(s.source, rc::Source::Search(_)))?;
            return Some((section.title.clone(), None, None));
        };
        let own = match row {
            InboxRow::Group(g) => Some(g),
            InboxRow::Item(_) => None,
        };
        // Innermost first, so the section is last.
        let over: Vec<&view::Heading> = own.into_iter().chain(view::headings_over(rows, &self.inbox_titles, i, self.top_heading())).map(|g| &self.inbox_titles[g]).collect();
        let section = over.last()?;
        self.sections.iter().find(|s| s.title == section.title && matches!(s.source, rc::Source::Search(_)))?;
        let folder = over.iter().find(|h| h.depth == 1).map(|h| h.title.clone());
        Some((section.title.clone(), folder, self.notification_at(i).and_then(|n| n.key())))
    }

    /// Moves the cursor to the row at `place`, if it shows.
    fn move_to_place(&mut self, place: (String, Option<String>, Option<String>)) {
        if let Some(row) = (0..self.inbox_rows.rows.len()).find(|&i| self.place(i).as_ref() == Some(&place)) {
            self.move_inbox(row);
        }
    }

    /// Cuts a folder and the PRs in it, which hides them.
    fn cut_folder(&mut self, section: &str, name: &str) {
        let Some(shelf) = self.shelves.get_mut(section) else { return };
        let Some(at) = shelf.folders.iter().position(|f| f.name == name) else { return };
        let folder = shelf.folders.remove(at);
        self.hidden.extend(folder.prs.iter().cloned());
        self.register = Some(Cut::Folder(folder));
        self.changed();
        self.layout_inbox();
    }

    /// Whether the inbox row `from` can be dragged to row `to`: a PR or a folder, within its section.
    fn can_drop(&self, from: usize, to: usize) -> bool {
        match (self.place(from), self.place(to)) {
            (Some((section, folder, pr)), Some((there, ..))) => section == there && (pr.is_some() || folder.is_some()) && !self.drag_group(from).contains(&to),
            _ => false,
        }
    }

    /// The inbox rows that move when row `from` is dragged: it, or if it's a PR in the selection, the
    /// selected PRs of its section.
    fn drag_group(&self, from: usize) -> Vec<usize> {
        let (Some((section, _, Some(_))), true) = (self.place(from), self.inbox_at.anchor.is_some() && self.inbox_at.range().contains(&from)) else {
            return vec![from];
        };
        self.inbox_at.range().filter(|&i| matches!(self.place(i), Some((s, _, Some(_))) if s == section)).collect()
    }

    /// Moves the dragged inbox row `from` below row `to`, or above it. A PR dropped on a heading goes first
    /// under it. With `first`, it goes before row `to` whatever that is: first in its section.
    fn drop_row(&mut self, from: usize, to: usize, above: bool, first: bool) {
        let (Some((section, folder, pr)), Some((_, to_folder, to_pr))) = (self.place(from), self.place(to)) else { return };
        let cut = match (pr, folder) {
            (Some(_), _) => Cut::Prs(self.drag_group(from).into_iter().filter_map(|i| self.place(i)?.2).collect()),
            // A folder dropped on itself stays put.
            (None, Some(name)) if to_folder.as_ref() != Some(&name) => {
                let Some(shelf) = self.shelves.get_mut(&section) else { return };
                let Some(at) = shelf.folders.iter().position(|f| f.name == name) else { return };
                Cut::Folder(shelf.folders.remove(at))
            }
            _ => return,
        };
        let above = first || (above && (to_pr.is_some() || matches!(cut, Cut::Folder(_))));
        self.put(cut, to, above);
    }

    /// The inbox row being dragged, once it's moved far enough to mean it, and how far down it's moved.
    fn dragging(&self) -> Option<(usize, f64)> {
        let (from, (down, now)) = (self.drag?, self.drag_y?);
        let movable = self.screen == Screen::Inbox && matches!(self.place(from), Some((_, folder, pr)) if folder.is_some() || pr.is_some());
        (movable && (now - down).abs() > 4.0).then_some((from, now - down))
    }

    /// Whether `x` across the page is on the line between the file tree and the diff.
    fn on_tree_edge(&self, x: f64) -> bool {
        self.tree_w() > 0.0 && (x - self.tree_w()).abs() <= 4.0
    }

    fn mouse_up(&mut self) {
        // The file tree stays as wide as it was dragged.
        if std::mem::take(&mut self.resizing) {
            self.tree_width = self.tree_w();
            save_item(TREE_W_KEY, &self.tree_width.to_string());
        }
        // A tab that was moved lands where it is.
        if let Some((tab, slot)) = self.strip.release() {
            self.move_section(tab, slot as isize - tab as isize);
            return self.draw();
        }
        let dragging = self.dragging();
        let (from, to, tab) = (self.drag.take(), self.drop.take(), self.drop_tab.take());
        (self.drag_y, self.drag_since) = (None, None);
        if let (Some(from), Some(tab), Some(_)) = (from, tab, dragging) {
            // On its own section's tab, what was dragged goes first in the section. A PR is in the sections
            // whose searches find it, so another tab isn't somewhere it can go.
            self.message.clear();
            match tab == self.inbox_tab {
                true if !self.drag_group(from).contains(&0) => self.drop_row(from, 0, true, true),
                true => {}
                false => self.message = "A PR shows in the sections whose searches find it: it can't be moved to another".into(),
            }
            self.opening = false;
        } else if let (Some(from), Some((to, above)), Some((_, moved))) = (from, to, dragging) {
            // The dropped row settles into place from where it was let go.
            if let Some(top) = self.inbox_anim.rows.tops.get_mut(from) {
                *top += moved;
            }
            self.drop_row(from, to, above, false);
            self.opening = false;
        } else if let (Some(from), None, Screen::Inbox) = (from, dragging, &self.screen) {
            // A click inside the selection that didn't drag it.
            if self.inbox_at.anchor.is_some() && from < self.inbox_rows.rows.len() {
                self.inbox_at.anchor = None;
                self.move_inbox(from);
            }
        }
        // A double click does what Enter does.
        if std::mem::take(&mut self.opening) {
            self.run(Action::Open, None);
        }
        self.draw();
    }

    /// Whether this press on `target` (in the file tree or not, and the row) is the second of a double click.
    /// Presses are counted in pairs, so two double clicks in a row are two, not a double and a triple. A
    /// press on something else starts over.
    fn doubled(&mut self, e: &MouseEvent, target: (bool, usize)) -> bool {
        let same = self.pressed.replace(target) == Some(target);
        same && e.detail() % 2 == 0
    }

    /// The first key bound to `action`, to hint at beside what the mouse can do.
    fn key_of(&self, action: Action) -> String {
        let keymap = if self.screen == Screen::Inbox { &self.keymap.0 } else { &self.keymap.1 };
        let keys = |mode| keymap.keys(mode, action).into_iter().next();
        let keys = keys(self.mode()).or_else(|| keys(Mode::Normal)).or_else(|| keys(Mode::Visual));
        // Vim keys read as vim writes them; standard ones as keyboards are labelled.
        keys.map(|keys| if self.standard { keymap::spelled(&keys) } else { keys }).unwrap_or_default()
    }

    /// How to run `action` from the keyboard: its first key, or else its name on the command line.
    fn hint_of(&self, action: Action) -> String {
        Some(self.key_of(action)).filter(|keys| !keys.is_empty()).unwrap_or_else(|| format!(":{}", commands::of(action).name))
    }

    /// Labels the toolbar's buttons with the keys that do the same.
    fn label_buttons(&self) {
        let hints = [
            ("back", "Back to the inbox", self.key_of(Action::Back)),
            ("undo", "Undo", self.key_of(Action::Undo)),
            ("redo", "Redo", self.key_of(Action::Redo)),
            ("refresh", "Refresh from GitHub", if self.standard { self.key_of(Action::Refresh) } else { ":e".into() }),
            ("save", "Write your edits to GitHub", if self.standard { self.key_of(Action::Write) } else { ":w".into() }),
        ];
        self.header.label(&hints.map(|(name, what, keys)| (name, format!("{what} ({keys})"))));
    }

    /// Fills in the header: where you are, how much there is and what's waiting to be written, and who you are.
    fn fill_header(&self) {
        let pending = self.edits.done.len() + self.edits.reviews.len() + self.edits.requests.len() + self.edits.subscribe.len() + self.edits.transitions.len() + self.edits.rewrites.len() + self.edits.resolves.len();
        let real = self.inbox.notifications.iter().filter(|n| n.is_notification()).count();
        // A PR several searches found counts once.
        let found = self.inbox.notifications.iter().filter(|n| !n.is_notification()).filter_map(|n| n.key()).collect::<BTreeSet<_>>().len();
        let (title, counts) = match &self.screen {
            Screen::Inbox => ("Inbox", vec![(real, "notifications"), (found, "from searches")]),
            Screen::Pr(key) => (key.as_str(), vec![(self.news(key).len(), "new since you last looked")]),
        };
        let refreshing = match &self.screen {
            Screen::Inbox => self.loading.contains("inbox"),
            Screen::Pr(key) => self.loading.contains(key),
        };
        // A refresh says what it's doing, when it knows.
        let doing = self.progress.as_ref().filter(|_| self.screen == Screen::Inbox).map_or("refreshing…".to_string(), |(what, _)| format!("{what}…"));
        let notes = [(demo(), "demo, with made-up PRs".into()), (pending > 0, format!("{pending} to write")), (self.owned_only, "files you own only".into()), (refreshing, doing)];
        let done = self.progress.as_ref().filter(|_| self.screen == Screen::Inbox).map_or(0.0, |(_, done)| *done);
        let _ = self.progress_bar.style().set_property("width", &format!("{}%", done * 100.0));
        let counts = counts.into_iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}"));
        let summary = counts.chain(notes.into_iter().filter(|(on, _)| *on).map(|(_, note)| note)).collect::<Vec<_>>().join(" · ");
        let login = &self.inbox.me.login;
        // Undo, redo and save are greyed out while there's nothing for them to do. Only a PR has somewhere to
        // go back to.
        let able = [("undo", self.history.can_undo()), ("redo", self.history.can_redo()), ("save", !self.to_write().is_empty())];
        let picture = if login.is_empty() { String::new() } else { picture(&model::avatar_of(login)) };
        self.header.fill(&page::Shows { title, summary: &summary, name: login, picture: &picture, able: &able, hidden: &[("back", self.screen == Screen::Inbox)], busy: refreshing });
    }

    fn press_button(&mut self, e: &MouseEvent) {
        self.close_menu();
        let name = page::Header::pressed(e);
        // A click on the header itself, not on a button, selects nothing.
        if name.is_none() {
            self.hide_cursor();
        }
        match name.as_deref() {
            Some("back") => self.run(Action::Back, None),
            Some("undo") => self.run(Action::Undo, None),
            Some("redo") => self.run(Action::Redo, None),
            Some("refresh") => self.run(Action::Refresh, None),
            Some("save") => self.run(Action::Write, None),
            Some("write") => self.run(Action::Write, None),
            Some("cancel") => self.run(Action::Back, None),
            _ => {}
        }
        self.draw();
    }

    /// Shows `hint` when the mouse rests on the canvas: what a click there does, and the keys for it.
    fn set_hint(&mut self, what: &str, action: Option<Action>) {
        let hint = match action.map(|a| self.key_of(a)).filter(|keys| !keys.is_empty()) {
            Some(keys) => format!("{what} ({keys})"),
            None => what.to_string(),
        };
        if hint != self.hint {
            let _ = self.canvas.set_attribute("title", &hint);
            self.hint = hint;
        }
    }

    /// Puts what was cut below the cursor, or above it: PRs beside the cursor's PR or into its folder, a
    /// folder beside the cursor's folder. PRs only go in the section whose search found them.
    fn paste(&mut self, above: bool) {
        match self.register.clone() {
            Some(cut) => self.put(cut, self.inbox_at.row, above),
            None => self.message = "Nothing to paste".into(),
        }
    }

    /// Puts PRs or a folder below row `to`, or above it, and shows them if they were hidden.
    fn put(&mut self, cut: Cut, to: usize, above: bool) {
        let Some((section, folder, pr)) = self.place(to) else {
            return self.message = "Only search sections can be arranged".into();
        };
        let keys = match &cut {
            Cut::Prs(keys) => keys.clone(),
            Cut::Folder(folder) => folder.prs.clone(),
        };
        // A PR several searches found can be arranged in each of their sections.
        let found_by = |key: &String| self.inbox.notifications.iter().filter(|n| n.key().as_ref() == Some(key)).filter_map(|n| n.section).collect::<Vec<_>>();
        let here = self.sections.iter().position(|s| s.title == section);
        if let Some(stray) = keys.iter().find(|key| !found_by(key).is_empty() && !found_by(key).iter().any(|s| Some(*s) == here)) {
            return self.message = format!("{stray} isn't in this section's search");
        }
        // The PRs in no folder, as shown, so the pasted ones can go between them.
        let loose = (0..self.inbox_rows.rows.len()).filter_map(|i| self.place(i)).filter(|(s, f, _)| *s == section && f.is_none()).filter_map(|(.., pr)| pr).collect();
        let shelf = self.shelves.entry(section.clone()).or_default();
        let folder_at = folder.as_ref().and_then(|name| shelf.folders.iter().position(|f| f.name == *name));
        let landed = match cut {
            Cut::Prs(_) => {
                // Above a folder's heading is the end of whatever comes before it.
                let before = folder_at.and_then(|at| at.checked_sub(1)).map(|at| shelf.folders[at].name.clone());
                let (folder, spot) = match (&pr, above) {
                    (Some(pr), true) => (folder, Spot::Before(pr)),
                    (Some(pr), false) => (folder, Spot::After(pr)),
                    (None, true) if folder.is_some() => (before, Spot::Last),
                    (None, _) => (folder, Spot::First),
                };
                if folder.is_none() {
                    shelf.loose = loose;
                }
                shelf.remove(&keys);
                shelf.put(&keys, folder.as_deref(), spot);
                (section, folder, keys.first().cloned())
            }
            Cut::Folder(cut) => {
                if shelf.folders.iter().any(|f| f.name == cut.name) {
                    return self.message = format!("This section already has a folder named {}", cut.name);
                }
                shelf.remove(&keys);
                let name = cut.name.clone();
                shelf.folders.insert(folder_at.map_or(0, |at| at + !above as usize), cut);
                (section, Some(name), None)
            }
        };
        keys.iter().for_each(|key| _ = self.hidden.remove(key));
        self.changed();
        self.layout_inbox();
        self.move_to_place(landed);
    }

    fn notification_at(&self, row: usize) -> Option<&model::Notification> {
        match self.inbox_rows.rows.get(row)? {
            InboxRow::Item(n) => self.inbox.notifications.get(*n),
            InboxRow::Group(_) => None,
        }
    }

    /// The live rows that `pick` picks, each with how long it has been live.
    fn live_rows(&self, pick: impl Fn(&LiveRow) -> Option<usize>) -> Vec<(usize, f64)> {
        self.live.since(js_sys::Date::now(), pick)
    }

    /// The row at a place on the page, of those whose text can go round.
    fn spot_under(&self, x: f64, y: f64) -> Option<LiveRow> {
        match &self.screen {
            Screen::Inbox if self.tabs && y < view::TABS_H => match self.strip.bar.at(x, y) {
                Some(Strip::Tab(tab)) => Some(LiveRow::Tab(tab)),
                _ => None,
            },
            Screen::Inbox => {
                let (rows, at) = (&self.inbox_rows, y + self.inbox_at.scroll);
                let row = rows.first_below(at);
                (row < rows.rows.len() && y >= self.inbox_top() && at < rows.height).then_some(LiveRow::Inbox(row))
            }
            Screen::Pr(key) => self.tree_hit(key, x, y).map(LiveRow::Tree).or_else(|| match self.pr_hit(key, x, y)? {
                Hit::Fold(i) | Hit::Arrow(i) | Hit::Details(i) | Hit::Expand(i) | Hit::Link(i, _) | Hit::Image(i) | Hit::Row(i) => Some(LiveRow::Pr(i)),
            }),
        }
    }

    /// Says which rows are live now: the cursor's, and the one under the mouse.
    fn keep_live(&mut self, now: f64) {
        let cursor = match &self.screen {
            _ if self.no_cursor => None,
            Screen::Inbox => Some(LiveRow::Inbox(self.inbox_at.row)),
            Screen::Pr(key) if self.tree_focus => self.pr_views.get(key).map(|view| LiveRow::Tree(view.tree.row)),
            Screen::Pr(_) => Some(LiveRow::Pr(self.at().row)),
        };
        let rows: Vec<LiveRow> = cursor.into_iter().chain(self.mouse_on).collect();
        self.live.keep(&rows, now);
        self.tab_live = self.live.since(now, |spot| match spot {
            LiveRow::Tab(tab) => Some(*tab),
            _ => None,
        });
    }

    fn move_inbox(&mut self, row: usize) {
        self.inbox_at.row = row;
        reveal(&self.inbox_rows, &mut self.inbox_at, inbox_top(self.tabs), self.size.1 - STATUS_H, ITEM_H);
        self.fetch_ahead(row);
    }

    /// Fetches the PR on inbox row `row` ahead of time, and the ones just after and before it, so opening
    /// them is instant.
    fn fetch_ahead(&mut self, row: usize) {
        let near = row.saturating_sub(1)..=row + 3;
        let keys: Vec<String> = near.filter_map(|i| self.notification_at(i)?.key()).collect();
        for key in keys {
            self.ensure_pr(&key);
        }
    }

    fn jump_to(&mut self, (screen, row): (Screen, usize)) {
        match &screen {
            Screen::Inbox => {
                self.show(screen);
                self.inbox_at.anchor = None;
                self.inbox_at.row = row.min(self.inbox_rows.rows.len().saturating_sub(1));
                reveal(&self.inbox_rows, &mut self.inbox_at, inbox_top(self.tabs), self.size.1 - STATUS_H, ITEM_H);
            }
            Screen::Pr(key) => {
                let key = key.clone();
                self.ensure_pr(&key);
                self.show(screen);
                let last = self.pr_rows.rows.len().saturating_sub(1);
                self.pr_views.entry(key.clone()).or_default().at.anchor = None;
                self.move_pr(&key, row.min(last));
            }
        }
    }

    /// Fetches the stats, reviewers and CODEOWNERS of a PR that isn't in the inbox.
    fn load_summary(&mut self, key: &str) {
        let Some(token) = self.token.clone() else { return };
        let Some((repo, number)) = key.split_once('#').and_then(|(r, n)| Some((r.to_string(), n.parse().ok()?))) else { return };
        if self.inbox.summaries.contains_key(key) {
            return;
        }
        let prs = [(repo.clone(), number)];
        let repos = if self.inbox.codeowners.contains_key(&repo) { vec![] } else { vec![repo] };
        let body = serde_json::json!({ "query": github::summary_query(&prs, &repos) }).to_string();
        spawn_local(async move {
            let result = api::call(&token, "POST", &format!("{API}/graphql"), Some(&body)).await;
            with_app(|app| {
                match result.and_then(|json| github::summaries(&json, &prs, &repos)) {
                    Ok((summaries, codeowners)) => {
                        app.inbox.summaries.extend(summaries);
                        app.inbox.codeowners.extend(codeowners);
                        app.inbox_changed();
                        app.relayout();
                    }
                    Err(e) => app.message = format!("Couldn't load the PR's reviewers: {e}"),
                }
                app.draw();
            })
        });
    }

    /// Goes where `url` leads: to the PR here when it's one, else to the page in the browser.
    fn follow(&mut self, url: &str) {
        // A reference like #12 is to something in this PR's repo.
        let here = match &self.screen {
            Screen::Pr(key) => key.split('#').next().unwrap_or_default(),
            Screen::Inbox => "",
        };
        let named = if url.starts_with('#') { format!("{here}{url}") } else { url.to_string() };
        let known = |key: &String| self.prs.contains_key(key) || self.inbox.summaries.contains_key(key) || self.inbox.notification_for(key).is_some();
        match model::parse_pr(&named) {
            Some(key) if url.contains("github.com/") || known(&key) => self.open_pr(key),
            // A reference may be to an issue. GitHub sends its issue page on to the PR when it's one.
            Some(key) if !url.contains("://") => open_url(&format!("https://github.com/{}", key.replacen('#', "/issues/", 1))),
            _ => open_url(url),
        }
    }

    fn open_pr(&mut self, key: String) {
        self.ensure_pr(&key);
        self.show(Screen::Pr(key));
    }

    /// Goes to what the URL names: a PR, or the inbox. The browser's back and forward buttons come here.
    fn follow_url(&mut self) {
        match url_pr() {
            Some(key) if self.screen != Screen::Pr(key.clone()) => {
                self.load_summary(&key);
                self.open_pr(key);
            }
            None if self.screen != Screen::Inbox => self.show(Screen::Inbox),
            _ => {}
        }
        self.draw();
    }

    fn show(&mut self, screen: Screen) {
        // Coming to a PR and leaving it are when you last looked at it. What's newer than the look before
        // this one shows as new while you're there.
        if screen != self.screen {
            let now: String = js_sys::Date::new_0().to_iso_string().into();
            if let Screen::Pr(key) = &self.screen {
                self.seen.insert(key.clone(), now.clone());
            }
            if let Screen::Pr(key) = &screen {
                let before = self.seen.insert(key.clone(), now);
                self.pr_views.entry(key.clone()).or_default().since = before;
            }
            if let Ok(json) = serde_json::to_string(&self.seen) {
                save_item(SEEN_KEY, &json);
            }
        }
        self.screen = screen;
        // The URL names the PR on screen, so a reload comes back to it and the browser's back button leaves it.
        let on = match &self.screen {
            Screen::Pr(key) => Some(key.clone()),
            Screen::Inbox => None,
        };
        if on != url_pr() {
            let window = web_sys::window().unwrap();
            // The page's own address, with its query: a demo stays one.
            let page = window.location().pathname().unwrap_or_default() + &window.location().search().unwrap_or_default();
            let url = on.map_or(page, |key| format!("#{}", key.replacen('#', "/pull/", 1)));
            let _ = window.history().and_then(|history| history.push_state_with_url(&JsValue::NULL, "", Some(&url)));
        }
        self.hover_arrow = None;
        (self.hover, self.hover_tree) = (None, None);
        self.tree_focus = false;
        self.snap = true;
        self.relayout();
    }

    fn run_pr(&mut self, key: &str, action: Action, count: Option<usize>) {
        if self.tree_focus {
            return self.run_tree(key, action, count);
        }
        let Some(pr) = self.prs.get(key) else { return };
        let at = &self.pr_views.entry(key.to_string()).or_default().at;
        let cursor = at.row;
        let rows = &self.pr_rows;
        let Some(&row) = rows.rows.get(cursor) else { return };
        if let Some(next) = view::motion(rows, cursor, action, count, self.size.1, &|r| r != Row::Editor) {
            return self.move_pr(key, next);
        }
        let jump = |want: &dyn Fn(Row) -> bool, forward: bool| {
            (0..count.unwrap_or(1)).fold(cursor, |c, _| view::find(&rows.rows, c, forward, want).unwrap_or(c))
        };
        let file = |r: Row| matches!(r, Row::File(_));
        let hunk = |r: Row| matches!(r, Row::Hunk(..));
        let owned = |r: Row| matches!(r, Row::File(f) if pr.files[f].mine);
        let comment = |r: Row| matches!(r, Row::Thread(_, 0) | Row::Note(_, 0) | Row::Draft(_));
        let target = match action {
            Action::NextFile => Some(jump(&file, true)),
            Action::PrevFile => Some(jump(&file, false)),
            Action::NextHunk => Some(jump(&hunk, true)),
            Action::PrevHunk => Some(jump(&hunk, false)),
            Action::NextOwned => Some(jump(&owned, true)),
            Action::PrevOwned => Some(jump(&owned, false)),
            Action::NextThread => Some(jump(&comment, true)),
            Action::PrevThread => Some(jump(&comment, false)),
            Action::NextObject => Some(jump(&view::object, true)),
            Action::PrevObject => Some(jump(&view::object, false)),
            _ => None,
        };
        if let Some(target) = target {
            return self.move_pr(key, target);
        }
        let url = pr.url.clone();
        // The page an event is about.
        let about = match row {
            Row::Event(e) => pr.events[e].url.clone(),
            _ => String::new(),
        };
        let visual = at.anchor.is_some();
        // A selection takes in the whole of the units it starts and ends in.
        let range = *rows.unit(*at.range().start()).start()..=*rows.unit(*at.range().end()).end();
        let unit = rows.unit(cursor);
        let link = unit.clone().flat_map(|i| self.links(key, i)).next();
        let picture = unit.clone().find(|&i| self.box_line(key, i).is_some_and(|l| l.image.is_some()));
        let summary = self.is_summary(key, cursor);
        match (action, row) {
            (Action::Visual, _) => {
                let at = &mut self.pr_views.get_mut(key).unwrap().at;
                at.anchor = at.anchor.xor(Some(cursor));
            }
            (Action::Fold | Action::FoldOpen | Action::FoldClose | Action::FoldAll | Action::UnfoldAll, _) => self.fold(key, action),
            (Action::Open, Row::Thread(..) | Row::Note(..)) if picture.is_some() => self.zoom_in(key, picture.unwrap()),
            (Action::Open, Row::Thread(..) | Row::Note(..)) if link.is_some() => self.follow(&link.unwrap()),
            (Action::Open, Row::Event(_)) if !about.is_empty() => self.follow(&about),
            (Action::Open, Row::Thread(..) | Row::Note(..)) if summary => self.toggle_details(key, cursor),
            (Action::Open, Row::Reviewers) if self.reviewers(key).is_empty() => self.run(Action::Request, None),
            (Action::Open, Row::Thread(_, 0) | Row::Note(_, 0) | Row::File(_) | Row::Reviewers | Row::Reviewer(_)) => self.fold(key, Action::Fold),
            // Writing on the reviewers asks for another. So does Enter while there are none to unfold.
            (Action::Comment | Action::Reply, Row::Reviewers | Row::Reviewer(_)) => self.run(Action::Request, None),
            (Action::Open | Action::Comment, Row::Draft(d)) if !visual => self.edit_draft(key, d),
            (Action::Open, Row::Hunk(f, h)) => self.show_more(key, f, h, count.unwrap_or(1) as u32 * MORE_LINES),
            (Action::Open, Row::More(f)) => self.show_more(key, f, usize::MAX, count.unwrap_or(1) as u32 * MORE_LINES),
            (Action::Open | Action::Comment | Action::Reply, Row::Line(..)) => self.new_draft(key, range),
            (Action::Open, Row::Title) => self.edit_verdict(key),
            // The keys that put the caret in text change the title, from the title there is.
            (Action::Comment | Action::Edit, Row::Title) => self.run(Action::Retitle, None),
            (Action::Open | Action::Comment | Action::Reply, Row::Compose) => self.compose_message(key, ""),
            (Action::Resolve, Row::Thread(t, _) | Row::Raised(t)) => self.toggle_resolved(key, t),
            // A thread listed under its review goes to where it is on the code. A reply starts from there.
            (Action::Open | Action::Reply, Row::Raised(t)) => {
                if self.go_to_thread(key, t) && action == Action::Reply {
                    self.reply_in_thread(key, t);
                }
            }
            (Action::Resolve, _) => self.message = "Put the cursor on a comment on the code".into(),
            // A reply to a comment on the code goes in its thread. With lines selected, it quotes them instead.
            (Action::Reply, Row::Thread(t, _)) if !visual => self.reply_in_thread(key, t),
            // Any other reply quotes the selected lines, or the cursor's.
            (Action::Reply, Row::Thread(_, 1..) | Row::Note(_, 1..)) => {
                let quote = self.quote(key, if visual { range } else { unit });
                self.compose_message(key, &quote);
            }
            (Action::Reply, _) => self.compose_message(key, ""),
            // On what you can edit, Enter and the keys that start a comment edit it instead. With lines
            // selected, they still quote them in a reply.
            (Action::Open, Row::Thread(_, l) | Row::Note(_, l)) if !visual && l > 0 && self.editable(key, row, l).is_some() => self.edit_comment(key, row, l),
            // The keys that put the caret in text edit any comment, yours or not: GitHub lets you edit other
            // people's where you're allowed to, and says so on writing when you aren't.
            (Action::Comment | Action::Edit, Row::Thread(_, l) | Row::Note(_, l)) if !visual && self.written(key, row, l).is_some() => self.edit_comment(key, row, l),
            (Action::Edit, Row::Draft(d)) => self.edit_draft(key, d),
            // Anywhere else, it's the description that's edited.
            (Action::Edit, _) => self.edit_description(key),
            (Action::Comment, Row::Thread(_, 1..) | Row::Note(_, 1..)) => {
                let quote = self.quote(key, if visual { range } else { unit });
                self.compose_message(key, &quote);
            }
            (Action::Open, Row::Verdict) | (Action::Comment, _) => self.compose_message(key, ""),
            (Action::NextTodo | Action::PrevTodo, _) => self.next_todo(key, action == Action::NextTodo),
            (Action::NextNew | Action::PrevNew, _) => self.next_new(key, action == Action::NextNew, count.unwrap_or(1)),
            (Action::Done, Row::Title | Row::Verdict | Row::Reviewers | Row::Reviewer(_) | Row::Draft(_)) => self.delete_in_pr(key, if visual { range } else { cursor..=cursor }),
            // Anything else is in a file, thread or comment, which is marked viewed.
            (Action::Done, _) => {
                let mut objects: Vec<Row> = (if visual { range } else { cursor..=cursor }).map(|i| view::object_of(&rows.rows, i)).collect();
                objects.dedup();
                self.toggle_dealt(key, objects);
            }
            (Action::Browse, _) => open_url(&url),
            _ => {}
        }
    }

    /// The files, threads and comments of PR `key` that you've dealt with, each by its first row.
    fn dealt_rows(&self, key: &str) -> BTreeSet<Row> {
        match (self.prs.get(key), self.dealt.get(key)) {
            (Some(pr), Some(dealt)) => view::dealt_rows(pr, dealt),
            _ => BTreeSet::new(),
        }
    }

    /// Marks the files, threads and comments that start at rows `objects` viewed, which folds them away. If
    /// they all are already, they're unmarked and unfolded.
    fn toggle_dealt(&mut self, key: &str, objects: Vec<Row>) {
        let Some(pr) = self.prs.get(key) else { return };
        let stamps: Vec<(Row, (String, String))> = objects.into_iter().filter_map(|row| Some((row, view::stamp(pr, row)?))).collect();
        let Some(&(first, _)) = stamps.first() else { return };
        let dealt = self.dealt.entry(key.to_string()).or_default();
        let all = stamps.iter().all(|(_, (name, now))| dealt.get(name) == Some(now));
        let view = self.pr_views.entry(key.to_string()).or_default();
        for (row, (name, now)) in stamps {
            if all {
                dealt.remove(&name);
            } else {
                dealt.insert(name, now);
            }
            let to = if all { view::FoldTo::Open } else { view::FoldTo::Close };
            view.folds.apply(&[row], 0..=0, true, to);
        }
        view.at.anchor = None;
        self.changed();
        let i = self.pr_rows.rows.iter().position(|&r| r == first).unwrap_or(self.at().row);
        self.move_pr(key, i.min(self.pr_rows.rows.len().saturating_sub(1)));
    }

    /// Goes to the next thing on the PR that you haven't dealt with, and after the last, to your review. Or
    /// goes back to the one before.
    fn next_todo(&mut self, key: &str, forward: bool) {
        let Some(pr) = self.prs.get(key) else { return };
        let todo = view::todo(pr, &self.dealt_rows(key), self.owned_only);
        // Where the cursor is in the order things are gone through, dealt with or not.
        let order = view::todo(pr, &BTreeSet::new(), self.owned_only);
        let place = |row: Row| order.iter().position(|&r| r == row);
        let here = place(view::object_of(&self.pr_rows.rows, self.at().row));
        let next = match (here, forward) {
            (Some(here), true) => todo.iter().copied().find(|&row| place(row) > Some(here)),
            (Some(here), false) => todo.iter().copied().rfind(|&row| place(row) < Some(here)),
            (None, true) => todo.first().copied(),
            (None, false) => todo.last().copied(),
        };
        // A thread in a folded file shows once the file unfolds.
        if let Some(Row::Thread(t, _)) = next.filter(|row| !self.pr_rows.rows.contains(row)) {
            let file = pr.files.iter().position(|f| f.path == pr.threads[t].path);
            if file.is_some_and(|f| self.pr_views.get_mut(key).is_some_and(|view| view.folds.files.remove(&f))) {
                self.relayout();
            }
        }
        if todo.is_empty() {
            self.message = "Everything is dealt with".into();
        }
        let rows = &self.pr_rows.rows;
        let review = || rows.iter().position(|r| matches!(r, Row::Verdict | Row::Compose)).filter(|_| forward);
        let to = next.and_then(|row| rows.iter().position(|&r| r == row)).or_else(review);
        self.pr_views.entry(key.to_string()).or_default().at.anchor = None;
        self.move_pr(key, to.unwrap_or(self.at().row));
    }

    /// The comments, threads and events of PR `key` that are new since you last looked, each by its first row.
    fn news(&self, key: &str) -> BTreeSet<Row> {
        match (self.prs.get(key), self.pr_views.get(key)) {
            (Some(pr), Some(view)) => view::news(pr, view.since.as_deref(), &self.inbox.me.login),
            _ => BTreeSet::new(),
        }
    }

    /// Goes to the `n`th next comment, thread or event that's new since you last looked, or the previous.
    fn next_new(&mut self, key: &str, forward: bool, n: usize) {
        let news = self.news(key);
        let Some(pr) = self.prs.get(key) else { return };
        // A new thread in a folded file shows once the file unfolds.
        let hidden = news.iter().filter(|row| !self.pr_rows.rows.contains(row)).filter_map(|row| match row {
            Row::Thread(t, _) => pr.files.iter().position(|f| f.path == pr.threads[*t].path),
            _ => None,
        });
        let hidden: Vec<usize> = hidden.collect();
        if let Some(view) = self.pr_views.get_mut(key).filter(|_| !hidden.is_empty()) {
            hidden.iter().for_each(|f| _ = view.folds.files.remove(f));
            self.relayout();
        }
        let rows = &self.pr_rows.rows;
        let cursor = self.at().row;
        let to = (0..n).fold(cursor, |c, _| view::find(rows, c, forward, |r| news.contains(&r)).unwrap_or(c));
        if to == cursor {
            self.message = if news.is_empty() { "Nothing is new since you last looked" } else { "No more that's new" }.into();
        }
        self.pr_views.entry(key.to_string()).or_default().at.anchor = None;
        self.move_pr(key, to);
    }

    /// The reviewers and code owners shown under the PR's title.
    fn reviewers(&self, key: &str) -> Vec<view::Entry> {
        let needs = self.needs.get(key).map_or(&[][..], |n| n);
        view::reviewers(self.inbox.summaries.get(key), needs, &self.inbox.me.names(), self.edits.requests.get(key))
    }

    fn move_pr(&mut self, key: &str, row: usize) {
        let at = &mut self.pr_views.entry(key.to_string()).or_default().at;
        at.row = self.pr_rows.land(row);
        reveal(&self.pr_rows, at, 0.0, self.size.1 - STATUS_H, SCROLL_MARGIN);
        self.sync_tree();
    }

    /// Gives the keyboard to the file tree, showing it if it's hidden, or back to the diff.
    fn focus_tree(&mut self, tree: bool) {
        if !matches!(self.screen, Screen::Pr(_)) {
            return;
        }
        if tree && self.tree_w() == 0.0 {
            self.tree_shown = true;
            self.relayout();
        }
        self.tree_focus = tree && self.tree_w() > 0.0;
        self.sync_tree();
    }

    /// How wide the file tree is: nothing on the inbox, when hidden, or when the window is too narrow.
    fn tree_w(&self) -> f64 {
        let shown = self.tree_shown && matches!(self.screen, Screen::Pr(_)) && self.size.0 >= 900.0;
        // It leaves the diff room to be read.
        if shown { self.tree_width.min((self.size.0 - 480.0).max(render::TREE_MIN_W)) } else { 0.0 }
    }

    /// How wide the PR's diff and comments are, beside the tree.
    fn pr_w(&self) -> f64 {
        self.size.0 - self.tree_w()
    }

    /// The file tree of PR `key`, of the files shown.
    fn tree_nodes(&self, key: &str) -> Vec<tree::Node> {
        let (Some(pr), Some(view)) = (self.prs.get(key), self.pr_views.get(key)) else { return Vec::new() };
        let shown = pr.files.iter().enumerate().filter(|(_, f)| f.mine || !self.owned_only);
        // A moved file shows twice: where it is, and where it was.
        let places = shown.flat_map(|(i, f)| std::iter::once((i, f.path.as_str(), false)).chain(f.from.as_deref().map(|from| (i, from, true))));
        tree::nodes(places, &view.tree.collapsed)
    }

    /// The file the PR's cursor is in.
    fn current_file(&self) -> Option<usize> {
        let rows = &self.pr_rows.rows;
        match rows.get(view::outer(rows, self.at().row).min(rows.len().checked_sub(1)?))? {
            Row::File(f) => Some(*f),
            _ => None,
        }
    }

    /// While the diff has the keyboard, the tree's cursor follows the file the diff's is in. Either way the
    /// tree scrolls to keep its cursor in view.
    fn sync_tree(&mut self) {
        let Screen::Pr(key) = self.screen.clone() else { return };
        let nodes = self.tree_nodes(&key);
        let current = self.current_file();
        let focus = self.tree_focus;
        let view_h = self.size.1 - STATUS_H - render::TREE_TOP;
        let Some(view) = self.pr_views.get_mut(&key) else { return };
        let tree = &mut view.tree;
        if !focus {
            if let Some(i) = nodes.iter().position(|n| matches!(n, tree::Node::File { file, was: false, .. } if Some(*file) == current)) {
                tree.row = i;
            }
        }
        tree.row = tree.row.min(nodes.len().saturating_sub(1));
        tree.anchor = tree.anchor.filter(|&anchor| anchor < nodes.len() && focus);
        let top = tree.row as f64 * render::TREE_ROW_H;
        if top < tree.scroll {
            tree.scroll = top;
        } else if top + render::TREE_ROW_H > tree.scroll + view_h {
            tree.scroll = top + render::TREE_ROW_H - view_h;
        }
    }

    /// Keys while the file tree has the keyboard. Moving onto a file shows it in the diff; Enter goes there.
    /// The rows of PR `key`'s file tree that are selected, or just its cursor's.
    fn tree_selected(&self, key: &str) -> RangeInclusive<usize> {
        let tree = self.pr_views.get(key).map(|view| &view.tree);
        let (row, anchor) = tree.map_or((0, None), |tree| (tree.row, tree.anchor));
        anchor.map_or(row..=row, |anchor| anchor.min(row)..=anchor.max(row))
    }

    /// The files those rows stand for, each once. A folder stands for the files under it when it's by itself
    /// or folded; unfolded in a selection, its files are there to be selected.
    fn tree_files(&self, key: &str) -> Vec<usize> {
        let (Some(pr), Some(view)) = (self.prs.get(key), self.pr_views.get(key)) else { return Vec::new() };
        let (nodes, selected) = (self.tree_nodes(key), self.tree_selected(key));
        let alone = selected.start() == selected.end();
        let mut files: Vec<usize> = Vec::new();
        for node in nodes.iter().skip(*selected.start()).take(selected.end() - selected.start() + 1) {
            let under: Vec<usize> = match node {
                tree::Node::File { file, .. } => vec![*file],
                tree::Node::Dir { path, .. } if alone || view.tree.collapsed.contains(path) => {
                    (0..pr.files.len()).filter(|&f| pr.files[f].path.starts_with(&format!("{path}/")) && (pr.files[f].mine || !self.owned_only)).collect()
                }
                tree::Node::Dir { .. } => Vec::new(),
            };
            files.extend(under.into_iter().filter(|file| !files.contains(file)).collect::<Vec<_>>());
        }
        files
    }

    /// Copies the paths of the tree's selected rows, or its cursor's: a file's, or a folder's.
    fn yank_tree(&mut self, key: &str) {
        let (Some(pr), nodes) = (self.prs.get(key), self.tree_nodes(key)) else { return };
        let selected = self.tree_selected(key);
        let paths: Vec<String> = nodes
            .iter()
            .skip(*selected.start())
            .take(selected.end() - selected.start() + 1)
            .map(|node| match node {
                tree::Node::File { file, was: true, .. } => pr.files[*file].from.clone().unwrap_or_default(),
                tree::Node::File { file, .. } => pr.files[*file].path.clone(),
                tree::Node::Dir { path, .. } => path.clone(),
            })
            .collect();
        let _ = web_sys::window().unwrap().navigator().clipboard().write_text(&paths.join("\n"));
        self.message = if paths.len() == 1 { format!("Copied {}", paths[0]) } else { format!("Copied {} paths", paths.len()) };
        if let Some(view) = self.pr_views.get_mut(key) {
            view.tree.anchor = None;
        }
    }

    /// What the menu offers for the tree's selected rows, or its cursor's.
    fn tree_offers(&self, key: &str) -> Vec<(&'static str, Action)> {
        let (nodes, selected) = (self.tree_nodes(key), self.tree_selected(key));
        let dealt = self.dealt_rows(key);
        let files = self.tree_files(key);
        let viewed = !files.is_empty() && files.iter().all(|&file| dealt.contains(&Row::File(file)));
        let target = match nodes.get(*selected.start()) {
            _ if selected.start() != selected.end() => menu::Target::TreeRows { viewed },
            Some(tree::Node::File { .. }) => menu::Target::TreeFile { viewed },
            Some(tree::Node::Dir { path, .. }) => menu::Target::TreeFolder { folded: self.pr_views.get(key).is_some_and(|view| view.tree.collapsed.contains(path)), viewed },
            None => return Vec::new(),
        };
        menu::items(target, false, &[])
    }

    fn run_tree(&mut self, key: &str, action: Action, count: Option<usize>) {
        let nodes = self.tree_nodes(key);
        let (dealt, files) = (self.dealt_rows(key), self.tree_files(key));
        let Some(view) = self.pr_views.get_mut(key) else { return };
        let (n, last) = (count.unwrap_or(1), nodes.len().saturating_sub(1));
        let page = ((self.size.1 - STATUS_H - render::TREE_TOP) / render::TREE_ROW_H) as usize;
        let row = view.tree.row;
        let to = match action {
            Action::Down => Some(row + n),
            Action::Up => Some(row.saturating_sub(n)),
            Action::Top => Some(count.map_or(0, |c| c - 1)),
            Action::Bottom => Some(count.map_or(last, |c| c - 1)),
            Action::HalfDown => Some(row + page / 2),
            Action::HalfUp => Some(row.saturating_sub(page / 2)),
            Action::PageDown => Some(row + page),
            Action::PageUp => Some(row.saturating_sub(page)),
            // The next file you haven't viewed, or the one before, going round at the ends. Generated files are passed over.
            Action::NextTodo | Action::PrevTodo => {
                let generated = |f: usize| self.prs.get(key).is_some_and(|pr| pr.files[f].generated);
                let todo = |&i: &usize| matches!(nodes[i], tree::Node::File { file, was: false, .. } if !dealt.contains(&Row::File(file)) && !generated(file));
                let ahead = (row + 1..nodes.len()).chain(0..row);
                if action == Action::NextTodo { ahead.clone().find(todo) } else { ahead.rev().find(todo) }
            }
            _ => None,
        };
        if matches!(action, Action::NextTodo | Action::PrevTodo) && to.is_none() {
            return self.message = "Every file is viewed".into();
        }
        if let Some(to) = to {
            view.tree.row = to.min(last);
            if let Some(tree::Node::File { file, .. }) = nodes.get(view.tree.row) {
                self.show_file(key, *file, false);
            }
            return self.sync_tree();
        }
        let Some(node) = nodes.get(row) else { return };
        match (action, node) {
            (Action::Visual, _) => view.tree.anchor = view.tree.anchor.xor(Some(row)),
            // Marking viewed takes in everything selected, and a folder's files.
            (Action::Done, _) => {
                view.tree.anchor = None;
                self.toggle_dealt(key, files.into_iter().map(Row::File).collect());
            }
            (Action::Open, tree::Node::File { file, .. }) => {
                self.tree_focus = false;
                self.show_file(key, *file, true);
            }
            (Action::Open | Action::Fold, tree::Node::Dir { path, .. }) => {
                if !view.tree.collapsed.remove(path) {
                    view.tree.collapsed.insert(path.clone());
                }
            }
            (Action::FoldOpen, tree::Node::Dir { path, .. }) => {
                view.tree.collapsed.remove(path);
            }
            (Action::FoldClose, tree::Node::Dir { path, .. }) => {
                view.tree.collapsed.insert(path.clone());
            }
            _ => {}
        }
        self.sync_tree();
    }

    /// Puts the PR's cursor on file `f`'s header, unfolding the file when `open`.
    fn show_file(&mut self, key: &str, f: usize, open: bool) {
        if open && self.pr_views.get_mut(key).is_some_and(|v| v.folds.files.remove(&f)) {
            self.relayout();
        }
        if let Some(i) = self.pr_rows.rows.iter().position(|&r| r == Row::File(f)) {
            self.pr_views.get_mut(key).unwrap().at.anchor = None;
            self.move_pr(key, i);
        }
    }

    /// Opens or closes the <details> in the comment box row `i` is in, and puts the cursor on the box's first row.
    /// Opens or closes the <details> whose summary is on row `i`, and no other. The cursor stays on it.
    fn toggle_details(&mut self, key: &str, i: usize) {
        let start = *view::box_rows(&self.pr_rows.rows, i).start();
        let first = self.pr_rows.rows[start];
        let (Some(pr), Some(view)) = (self.prs.get(key), self.pr_views.get(key)) else { return };
        let measure = |style, scale, c| self.measurer.measure(style, scale, c);
        let lines = view::said(view::comments(pr, first), render::box_text_w(self.pr_w(), self.char_w), &view.folds.open(first), &measure);
        // Which comment of the box the summary is in: one author line starts each.
        let comment = lines.iter().take(i - start + 1).filter(|(_, by)| by.is_some()).count().saturating_sub(1);
        let Some(nth) = lines.get(i - start).and_then(|(line, _)| line.details) else { return };
        let flip = (first, comment, nth);
        let view = self.pr_views.entry(key.to_string()).or_default();
        if !view.folds.flipped.remove(&flip) {
            view.folds.flipped.insert(flip);
        }
        view.at.anchor = None;
        self.relayout();
        self.move_pr(key, i);
    }

    /// Runs a fold command, like vim: on what the cursor is in, the comment or the file, or on a <details> when
    /// it's on one's summary. `zM` and `zR` fold and unfold every comment and file.
    fn fold(&mut self, key: &str, action: Action) {
        let summary = self.is_summary(key, self.at().row);
        let rows = &self.pr_rows.rows;
        let Some(view) = self.pr_views.get_mut(key) else { return };
        let cursor = view.at.row;
        // Where the cursor goes if its row is folded away: the box it was in, else its file.
        let stay = [rows[cursor], rows[*view::box_rows(rows, cursor).start()], rows[view::outer(rows, cursor)], Row::Reviewers, Row::Reviewer(0)];
        let stay = if matches!(rows[cursor], Row::Reviewers | Row::Reviewer(_)) { &stay[..] } else { &stay[..3] };
        let to = match action {
            Action::Fold => view::FoldTo::Toggle,
            Action::FoldOpen | Action::UnfoldAll => view::FoldTo::Open,
            _ => view::FoldTo::Close,
        };
        let inside = if matches!(rows[cursor], Row::Thread(..) | Row::Note(..)) { stay[1] } else { stay[2] };
        let inside = rows.iter().position(|&r| r == inside).unwrap_or(cursor);
        match action {
            // Also reaches comments inside folded files, which have no rows to target.
            Action::UnfoldAll => {
                view.folds.files.clear();
                view.folds.boxes.clear();
                view.folds.reviewers = true;
            }
            Action::FoldAll => view.folds.apply(rows, 0..=rows.len() - 1, true, to),
            _ if summary => view.folds.apply(rows, cursor..=cursor, false, to),
            _ => view.folds.apply(rows, inside..=inside, true, to),
        }
        view.at.anchor = None;
        self.relayout();
        let rows = &self.pr_rows.rows;
        let i = stay.iter().find_map(|was| rows.iter().position(|r| r == was)).unwrap_or(0);
        self.move_pr(key, i);
    }

    /// Row `i` of the open PR as text, when it's a line of a comment box.
    fn box_line(&self, key: &str, i: usize) -> Option<markdown::Line> {
        let (pr, view) = (self.prs.get(key)?, self.pr_views.get(key)?);
        let rows = &self.pr_rows.rows;
        let (Row::Thread(_, l) | Row::Note(_, l)) = rows[i] else { return None };
        let first = rows[*view::box_rows(rows, i).start()];
        let measure = |style, scale, c| self.measurer.measure(style, scale, c);
        let text_w = render::box_text_w(self.pr_w(), self.char_w);
        let lines = view::said(view::comments(pr, first), text_w, &view.folds.open(first), &measure);
        lines.into_iter().nth(l).map(|(line, _)| line)
    }

    /// What the mouse at (`x`, `y`) is over in the open PR.
    fn pr_hit(&self, key: &str, x: f64, y: f64) -> Option<Hit> {
        let x = x - self.tree_w();
        if x < 0.0 {
            return None;
        }
        let view = self.pr_views.get(key)?;
        let y = y + view.at.scroll;
        let rows = &self.pr_rows.rows;
        let i = self.pr_rows.first_below(y);
        let row = *rows.get(i).filter(|&&r| r != Row::Editor && y < self.pr_rows.height)?;
        let hit = match row {
            Row::File(_) if x < render::ARROW_W => Hit::Arrow(i),
            Row::File(_) | Row::Reviewers => Hit::Fold(i),
            Row::Hunk(..) | Row::More(_) => Hit::Expand(i),
            // The unfolded reviewers fold from their labels.
            Row::Reviewer(_) if x < render::PAD + render::REVIEWERS_LABEL_W => Hit::Fold(i),
            // Around a comment's box is empty space: beside it, and in the gaps above and below it.
            Row::Thread(..) | Row::Note(..) if x < render::code_x(self.char_w) || x > self.pr_w() - render::PAD => return None,
            Row::Thread(..) | Row::Note(..) if {
                let span = view::box_rows(rows, i);
                let (top, bottom) = (self.pr_rows.tops[*span.start()], self.pr_rows.tops[*span.end()] + self.pr_rows.h(*span.end()));
                y < top + view::BOX_GAP || y > bottom - view::BOX_GAP
            } =>
            {
                return None
            }
            Row::Thread(..) | Row::Note(..) if view.folds.boxes.contains(&rows[*view::box_rows(rows, i).start()]) => Hit::Fold(i),
            Row::Thread(..) | Row::Note(..) => {
                let line = self.box_line(key, i);
                let x = x - render::code_x(self.char_w) - view::BOX_PAD;
                let spans = line.iter().flat_map(|line| &line.spans);
                let link = spans.clone().find(|s| s.url.is_some() && s.x <= x && x < s.x + s.w).and_then(|s| s.url.clone());
                let summary = spans.clone().any(|s| s.text == "▸ " || s.text == "▾ ");
                let image = line.as_ref().and_then(|l| l.image.as_ref()).is_some_and(|m| m.x <= x && x < m.x + m.w);
                match link {
                    _ if image => Hit::Image(i),
                    Some(url) => Hit::Link(i, url),
                    None if summary => Hit::Details(i),
                    None => Hit::Row(i),
                }
            }
            _ => Hit::Row(i),
        };
        Some(hit)
    }

    /// Puts the cursor on row `i` for a click. With `extend`, visual mode spans from where the cursor was.
    fn select(&mut self, key: &str, i: usize, extend: bool) {
        let Some(view) = self.pr_views.get_mut(key) else { return };
        view.at.anchor = if extend { view.at.anchor.or(Some(view.at.row)) } else { None };
        view.at.row = self.pr_rows.land(i);
    }

    /// For each line of the comment box that starts at row `first`: which lines of its comment's text it
    /// shows, and whether it's an author's line.
    fn written_at(&self, key: &str, first: Row) -> Vec<(Option<(usize, usize)>, bool)> {
        let (Some(pr), Some(view)) = (self.prs.get(key), self.pr_views.get(key)) else { return Vec::new() };
        let measure = |style, scale, c| self.measurer.measure(style, scale, c);
        let said = view::said(view::comments(pr, first), render::box_text_w(self.pr_w(), self.char_w), &view.folds.open(first), &measure);
        said.iter().map(|(line, by)| (line.src, by.is_some())).collect()
    }

    /// Whether row `i` of the open PR is a <details> summary.
    fn is_summary(&self, key: &str, i: usize) -> bool {
        self.box_line(key, i).is_some_and(|line| line.spans.iter().any(|s| s.text == "▸ " || s.text == "▾ "))
    }

    /// The text of the comment lines in `range`, quoted for a reply: "> " before each.
    fn quote(&self, key: &str, range: RangeInclusive<usize>) -> String {
        let text = |line: markdown::Line| {
            let mut out = String::new();
            let mut end = 0.0;
            for span in line.spans {
                // Spans with a gap between them, like table cells, are words apart.
                if span.x > end + 1.0 && !out.is_empty() {
                    out.push(' ');
                }
                out += &span.text;
                end = span.x + span.w;
            }
            out.trim().to_string()
        };
        let lines: Vec<String> = range.filter_map(|i| self.box_line(key, i)).map(text).collect();
        lines.iter().map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n")
    }

    /// The links on row `i` of the open PR, when it's a line of a comment box.
    fn links(&self, key: &str, i: usize) -> Vec<String> {
        self.box_line(key, i).into_iter().flat_map(|line| line.spans).filter_map(|s| s.url).collect()
    }

    /// Opens the editor for a new comment on the diff lines in `range`.
    fn new_draft(&mut self, key: &str, range: RangeInclusive<usize>) {
        let rows = &self.pr_rows.rows;
        let (Row::Line(fa, ha, la), Row::Line(fb, hb, lb)) = (rows[*range.start()], rows[*range.end()]) else {
            self.message = "Start and end a comment on diff lines".into();
            return;
        };
        if fa != fb {
            self.message = "A comment's lines must be in one file".into();
            return;
        }
        let file = &self.prs[key].files[fa];
        if range.clone().any(|i| matches!(rows[i], Row::Line(f, h, l) if file.hunks[h].lines[l].expanded && f == fa)) {
            self.message = "GitHub only takes comments on lines in the diff".into();
            return;
        }
        let (side, line) = file.hunks[hb].lines[lb].anchor();
        let start = file.hunks[ha].lines[la].anchor();
        let draft = Draft { path: file.path.clone(), side, line, start: (start != (side, line)).then_some(start), body: String::new() };
        self.compose(key, Some(draft), None, String::new());
    }

    /// Shows `count` more lines of file `f` around its diff: above hunk `h`, or below the last hunk when `h` is
    /// past the end. The file is fetched the first time.
    fn show_more(&mut self, key: &str, f: usize, h: usize, count: u32) {
        let Some(pr) = self.prs.get(key) else { return };
        let file = &pr.files[f];
        let below = h >= file.hunks.len();
        if (below && !file.more_below()) || (!below && diff::hidden_above(&file.hunks, h) == 0) {
            self.message = "Nothing more to show".into();
            return;
        }
        let id = format!("{key}:{}", file.path);
        let Some(lines) = self.contents.get(&id) else {
            let (Some(token), false) = (self.token.clone(), self.loading.contains(&id)) else { return };
            self.loading.insert(id.clone());
            let repo = key.split('#').next().unwrap_or_default();
            let path: Vec<String> = file.path.split('/').map(|p| js_sys::encode_uri_component(p).into()).collect();
            let url = format!("{API}/repos/{repo}/contents/{}?ref={}", path.join("/"), pr.head);
            let (key, id) = (key.to_string(), id.clone());
            spawn_local(async move {
                let result = api::raw(&token, &url).await;
                with_app(|app| {
                    app.loading.remove(&id);
                    match result {
                        Ok(text) => {
                            app.contents.insert(id, text.lines().map(str::to_string).collect());
                            app.show_more(&key, f, h, count);
                        }
                        Err(e) => app.message = format!("Couldn't fetch the file: {e}"),
                    }
                    app.draw();
                })
            });
            return;
        };
        let pr = self.prs.get_mut(key).unwrap();
        let file = &mut pr.files[f];
        file.lines = Some(lines.len() as u32);
        diff::expand(&mut file.hunks, lines, h, count);
        syntax::hunks(&file.path, &mut file.hunks);
        // The cursor stays on the row it was on, which now has the new lines below it, or the hunk they joined.
        let at = self.at().row;
        self.relayout();
        let key = key.to_string();
        let last = self.pr_rows.rows.len().saturating_sub(1);
        self.move_pr(&key, at.min(last));
    }

    fn edit_draft(&mut self, key: &str, d: usize) {
        let draft = self.edits.reviews[key].drafts[d].clone();
        let body = draft.body.clone();
        self.compose(key, Some(draft), Some(d), body);
    }

    /// Opens the editor on your review's message, which GitHub shows as a comment on the PR, adding `quote` at
    /// its end.
    /// The comment that line `l` of the box at `row` belongs to, as GitHub has it, if you can edit it: the
    /// description, or a comment of yours.
    fn editable(&self, key: &str, row: Row, l: usize) -> Option<model::Written> {
        let written = self.written(key, row, l)?;
        (written.path == self.prs.get(key)?.description_path() || written.login == self.inbox.me.login).then_some(written)
    }

    /// The comment that line `l` of the box at `row` belongs to, as GitHub has it.
    fn written(&self, key: &str, row: Row, l: usize) -> Option<model::Written> {
        let pr = self.prs.get(key)?;
        let folds = &self.pr_views.get(key)?.folds;
        let measure = |style, scale, c| self.measurer.measure(style, scale, c);
        let lines = view::said(view::comments(pr, row), render::box_text_w(self.pr_w(), self.char_w), &folds.open(row), &measure);
        let comment = lines.iter().take(l + 1).filter_map(|(_, by)| *by).next_back()?;
        comment.written.clone()
    }

    /// Edits the description or a comment of yours, where it is. The caret starts on the cursor's line.
    fn edit_comment(&mut self, key: &str, row: Row, l: usize) {
        let Some(written) = self.written(key, row, l) else {
            return self.message = "There's no comment here to edit".into();
        };
        let cursor = self.at().row;
        let start = *view::box_rows(&self.pr_rows.rows, cursor).start();
        let first = self.pr_rows.rows[start];
        // A folded comment unfolds to be edited, and folds again after, back where it was on screen.
        let refold = self.pr_views.get_mut(key).is_some_and(|view| view.folds.boxes.remove(&first)).then(|| self.at().scroll);
        if refold.is_some() {
            self.relayout();
        }
        // A closed <details> stands for all that's in it, but it's edited from its first line.
        let closed = self.is_summary(key, cursor);
        let (Some(pr), Some(view)) = (self.prs.get(key), self.pr_views.get(key)) else { return };
        let measure = |style, scale, c| self.measurer.measure(style, scale, c);
        let said = view::said(view::comments(pr, first), render::box_text_w(self.pr_w(), self.char_w), &view.folds.open(first), &measure);
        // The comment's lines in its box: from under its author's line, to the next author's.
        let author = (0..=l.min(said.len().saturating_sub(1))).rev().find(|&k| said[k].1.is_some()).unwrap_or(0);
        let last = (author + 1..said.len()).take_while(|&k| said[k].1.is_none()).last();
        let text = self.text_of(&written);
        // Where the cursor's line was written, in the text.
        let line = said.get(l).filter(|_| l > author).and_then(|(line, _)| line.src).map(|(from, to)| {
            let before = |n: usize| text.split('\n').take(n).map(|line| line.encode_utf16().count() as u32 + 1).sum::<u32>();
            (before(from), before(if closed { from } else { to } + 1).saturating_sub(1))
        });
        let y = self.pr_rows.tops[self.at().row] - self.at().scroll;
        let inline = match last {
            Some(last) => Inline { first, lines: (author + 1, last), new: false, written, line, y, refold },
            None => Inline { first, lines: (author, author), new: true, written, line, y, refold },
        };
        self.compose_at(key, None, None, Some(inline), text);
    }

    /// Starts a reply in thread `t`, under its last comment, or goes on with one that's waiting to be sent.
    /// It's written where it will show, and sent with your other edits.
    fn reply_in_thread(&mut self, key: &str, t: usize) {
        let Some(path) = self.prs.get(key).and_then(|pr| Some(pr.reply_path(pr.threads.get(t)?.id))) else { return };
        self.edits.rewrites.entry(path).or_insert(model::Rewrite { key: key.to_string(), body: String::new() });
        self.pr_views.entry(key.to_string()).or_default().folds.boxes.remove(&Row::Thread(t, 0));
        self.relayout();
        // The reply is the thread's last comment: the cursor goes to its author's line, and it's edited there.
        let (Some(pr), Some(view)) = (self.prs.get(key), self.pr_views.get(key)) else { return };
        let measure = |style, scale, c| self.measurer.measure(style, scale, c);
        let said = view::said(&pr.threads[t].comments, render::box_text_w(self.pr_w(), self.char_w), &view.folds.open(Row::Thread(t, 0)), &measure);
        let Some(author) = said.iter().rposition(|(_, by)| by.is_some()) else { return };
        let Some(row) = self.pr_rows.rows.iter().position(|&r| r == Row::Thread(t, author)) else { return };
        self.pr_views.entry(key.to_string()).or_default().at.anchor = None;
        self.move_pr(key, row);
        self.edit_comment(key, Row::Thread(t, author), author);
    }

    /// Edits the PR's description, where it is. One with no words yet shows while it's edited.
    fn edit_description(&mut self, key: &str) {
        let Some(pr) = self.prs.get(key) else { return };
        if !pr.described {
            self.edits.rewrites.insert(pr.description_path(), model::Rewrite { key: key.to_string(), body: String::new() });
            self.relayout();
        }
        if let Some(i) = self.pr_rows.rows.iter().position(|&r| r == Row::Note(0, 0)) {
            self.move_pr(key, i);
            self.edit_comment(key, Row::Note(0, 0), 0);
        }
    }

    /// The text of a comment as you've edited it, or as GitHub has it.
    fn text_of(&self, written: &model::Written) -> String {
        self.edits.rewrites.get(&written.path).map_or(written.raw.clone(), |r| r.body.clone())
    }

    /// Makes `text` the comment's text. Text put back the way GitHub has it is no edit.
    fn rewrite(&mut self, key: &str, written: &model::Written, text: &str) {
        match text.trim_end() == written.raw.trim_end() {
            true => _ = self.edits.rewrites.remove(&written.path),
            false => _ = self.edits.rewrites.insert(written.path.clone(), model::Rewrite { key: key.to_string(), body: text.to_string() }),
        }
        self.pr_views.entry(key.to_string()).or_default().at.anchor = None;
        self.changed();
    }

    /// Resolves thread `t`, or unresolves it. Doing it twice leaves it as GitHub has it.
    /// Puts the cursor on thread `t` where it sits on the code, unfolding its file if that hides it. Says so
    /// and returns false when it can't be shown.
    fn go_to_thread(&mut self, key: &str, t: usize) -> bool {
        let at = |app: &App| app.pr_rows.rows.iter().position(|&r| r == Row::Thread(t, 0));
        if at(self).is_none() {
            let file = self.prs.get(key).and_then(|pr| pr.files.iter().position(|f| Some(&f.path) == pr.threads.get(t).map(|thread| &thread.path)));
            if file.is_some_and(|f| self.pr_views.get_mut(key).is_some_and(|view| view.folds.files.remove(&f))) {
                self.relayout();
            }
        }
        match at(self) {
            Some(row) => {
                self.jumps.record((self.screen.clone(), self.at().row));
                self.pr_views.entry(key.to_string()).or_default().at.anchor = None;
                self.move_pr(key, row);
            }
            None => self.message = "That comment's file isn't showing".into(),
        }
        at(self).is_some()
    }

    fn toggle_resolved(&mut self, key: &str, t: usize) {
        let Some(thread) = self.prs.get(key).and_then(|pr| pr.threads.get(t)) else { return };
        if thread.node.is_empty() {
            return self.message = "GitHub didn't say whether this thread is resolved".into();
        }
        if self.edits.resolves.remove(&thread.node).is_none() {
            self.edits.resolves.insert(thread.node.clone(), model::Resolve { key: key.to_string(), to: !thread.resolved });
        }
        self.changed();
    }

    fn compose_message(&mut self, key: &str, quote: &str) {
        let body = self.edits.reviews.get(key).map_or("", |r| &r.body);
        let text = match (body.is_empty(), quote.is_empty()) {
            (_, true) => body.to_string(),
            (true, false) => format!("{quote}\n\n"),
            (false, false) => format!("{body}\n\n{quote}\n\n"),
        };
        self.compose(key, None, None, text);
    }

    fn compose(&mut self, key: &str, draft: Option<Draft>, replaces: Option<usize>, text: String) {
        self.compose_at(key, draft, replaces, None, text);
    }

    /// Opens the editor with `text`: for a draft, your review's message, or a comment edited `inline`.
    fn compose_at(&mut self, key: &str, draft: Option<Draft>, replaces: Option<usize>, inline: Option<Inline>, text: String) {
        self.editor.set_value(&text);
        self.composing = Some(Composing { key: key.to_string(), draft, replaces, inline });
        self.pr_views.entry(key.to_string()).or_default().at.anchor = None;
        let _ = self.editor.style().set_property("display", "block");
        // The editor takes its width before its text is measured, or the text would wrap as it last did.
        self.relayout();
        self.position_editor();
        self.editor_input();
        // A comment edited in place stays where it is on screen. Anything else is brought into view.
        let y = self.composing.as_ref().and_then(|c| c.inline.as_ref()).filter(|i| i.line.is_some()).map(|i| i.y);
        if let Some(i) = self.composing.as_ref().and_then(|c| self.editor_row(c)) {
            match y {
                Some(_) => self.pr_views.entry(key.to_string()).or_default().at.row = i,
                None => self.move_pr(key, i),
            }
        }
        let _ = self.editor.focus();
        // The caret goes on the cursor's line of a comment, or else on the whole text.
        let line = self.composing.as_ref().and_then(|c| c.inline.as_ref()).and_then(|i| i.line);
        let (from, to) = line.unwrap_or((0, self.editor.value().encode_utf16().count() as u32));
        let _ = match std::mem::replace(&mut self.caret, Caret::End) {
            Caret::Start => self.editor.set_selection_range(from, from),
            Caret::End => self.editor.set_selection_range(to, to),
            Caret::All => self.editor.set_selection_range(from, to),
        };
        // The cursor's line starts in the editor where it showed on screen.
        if let (Some(y), Some(top)) = (y, self.composing.as_ref().and_then(|c| self.editor_top(c))) {
            self.scroll_pr_to(key, top + self.editor_y(from as usize) - y);
        }
        self.reveal_caret();
    }

    /// How far down the editor the text at `place` is, in UTF-16 units from its start: the top of the row it
    /// wraps onto.
    fn editor_y(&self, place: usize) -> f64 {
        let before: Vec<u16> = self.editor.value().encode_utf16().take(place).collect();
        // A row with nothing on it yet still counts.
        self.editor_mirror.set_text_content(Some(&format!("{}\u{200b}", String::from_utf16_lossy(&before))));
        self.editor_mirror.offset_height() as f64 - LINE_H
    }

    /// The line of the editor's text the caret is on: where it starts and ends, in UTF-16 units, and which
    /// line of the text it is.
    fn caret_span(&self) -> (usize, usize, usize) {
        let text: Vec<u16> = self.editor.value().encode_utf16().collect();
        let caret = (self.editor.selection_end().ok().flatten().unwrap_or(0) as usize).min(text.len());
        let newline = |&c: &u16| c == '\n' as u16;
        let start = text[..caret].iter().rposition(newline).map_or(0, |at| at + 1);
        let end = text[caret..].iter().position(newline).map_or(text.len(), |at| caret + at);
        (start, end, text[..caret].iter().filter(|c| newline(c)).count())
    }

    /// Scrolls PR `key` to `scroll`, or as near as its length allows.
    fn scroll_pr_to(&mut self, key: &str, scroll: f64) {
        let most = (self.pr_rows.height - self.size.1 + STATUS_H).max(0.0);
        self.pr_views.entry(key.to_string()).or_default().at.scroll = scroll.clamp(0.0, most);
    }

    /// Scrolls to keep the editor's caret on screen.
    fn reveal_caret(&mut self) {
        let Screen::Pr(key) = self.screen.clone() else { return };
        let Some(top) = self.composing.as_ref().and_then(|c| self.editor_top(c)) else { return };
        let caret = self.editor.selection_end().ok().flatten().unwrap_or(0) as usize;
        let top = top + self.editor_y(caret);
        let view_h = self.size.1 - STATUS_H;
        let at = &mut self.pr_views.entry(key).or_default().at;
        // A caret that's on screen stays put. One that's off it comes back with room to spare.
        if top < at.scroll {
            at.scroll = (top - SCROLL_MARGIN).max(0.0);
        } else if top + LINE_H > at.scroll + view_h {
            at.scroll = top + LINE_H + SCROLL_MARGIN - view_h;
        }
    }

    /// Saves the draft in the editor and closes it. An empty draft is deleted.
    fn commit_compose(&mut self) {
        // Which line of the text the caret is on, and how far down the screen the editor's text starts.
        let line = self.caret_span().2;
        let editor = self.composing.as_ref().and_then(|c| self.editor_top(c)).map(|top| top - self.at().scroll);
        let Some(c) = self.composing.take() else { return };
        let _ = self.editor_line.style().set_property("display", "none");
        // The text goes straight back to how it reads, with no move from where the editor had it.
        self.snap = true;
        let _ = self.editor.style().set_property("display", "none");
        let body = self.editor.value().trim_end().to_string();
        if let Some(inline) = c.inline {
            self.rewrite(&c.key, &inline.written, &body);
            let start = self.pr_rows.rows.iter().position(|&r| r == inline.first).unwrap_or(0);
            if let Some(scroll) = inline.refold {
                self.pr_views.entry(c.key.clone()).or_default().folds.boxes.insert(inline.first);
                self.relayout();
                self.move_pr(&c.key, start);
                self.scroll_pr_to(&c.key, scroll);
                let _ = self.canvas.focus();
                return;
            }
            // The cursor goes back to the line the caret was on, or the nearest written before it, and that
            // line shows where it started in the editor.
            let author = inline.lines.0 - !inline.new as usize;
            let written = self.written_at(&c.key, inline.first);
            let body = written.iter().enumerate().skip(author + 1).take_while(|(_, (_, author))| !author);
            let before = body.filter_map(|(l, (src, _))| src.filter(|(from, _)| *from <= line).map(|(from, _)| (l, from)));
            // A line that wraps shows on several rows: the first of them is where it starts.
            let first = before.fold(None, |best: Option<(usize, usize)>, (l, from)| best.filter(|(_, was)| *was == from).or(Some((l, from))));
            let (on, from) = first.unwrap_or((author, 0));
            let at = (start + on).min(self.pr_rows.rows.len().saturating_sub(1));
            self.move_pr(&c.key, at);
            if let Some(editor) = editor {
                let place: usize = self.editor.value().split('\n').take(from).map(|line| line.encode_utf16().count() + 1).sum();
                self.scroll_pr_to(&c.key, self.pr_rows.tops[at] - editor - self.editor_y(place));
                // A line that was off screen in the editor, or is folded away now, is brought back into view.
                let (top, scroll) = (self.pr_rows.tops[at], self.at().scroll);
                if top < scroll || top + self.pr_rows.h(at) > scroll + self.size.1 - STATUS_H {
                    self.move_pr(&c.key, at);
                }
            }
            let _ = self.canvas.focus();
            return;
        }
        let commit = self.head_of(&c.key);
        let Some(draft) = c.draft else {
            // A message needs a verdict to go with it; a plain comment's goes when its message does.
            self.edits.review(&c.key, &commit, |r| {
                r.verdict = match (r.verdict, body.is_empty()) {
                    (None, false) => Some(Verdict::Comment),
                    (Some(Verdict::Comment), true) => None,
                    (verdict, _) => verdict,
                };
                r.body = body;
            });
            self.changed();
            if let Some(i) = self.pr_rows.rows.iter().position(|&r| r == Row::Verdict) {
                self.move_pr(&c.key, i);
            }
            let _ = self.canvas.focus();
            return;
        };
        let mut landed = c.replaces;
        self.edits.review(&c.key, &commit, |r| match (c.replaces, body.is_empty()) {
            (Some(d), true) => {
                r.drafts.remove(d);
                landed = None;
            }
            (Some(d), false) => r.drafts[d].body = body,
            (None, true) => {}
            (None, false) => {
                r.drafts.push(Draft { body, ..draft });
                landed = Some(r.drafts.len() - 1);
            }
        });
        self.changed();
        if let Some(i) = landed.and_then(|d| self.pr_rows.rows.iter().position(|&r| r == Row::Draft(d))) {
            self.move_pr(&c.key, i);
        }
        let _ = self.canvas.focus();
    }

    fn editor_key(&mut self, e: &KeyboardEvent) {
        // Typing in the editor must not trigger shortcuts.
        e.stop_propagation();
        if e.is_composing() {
            return;
        }
        let save = e.key() == "Escape" || (e.key() == "Enter" && (e.ctrl_key() || e.meta_key()));
        if save {
            e.prevent_default();
            self.commit_compose();
            self.draw();
        }
    }

    /// Grows or shrinks the editor's row to fit what's typed.
    fn editor_input(&mut self) {
        self.reveal_caret();
        let style = self.editor.style();
        let _ = style.set_property("height", "0px");
        let lines = ((self.editor.scroll_height() as f64 / LINE_H).round() as usize).max(1);
        if lines != self.editor_lines || self.composing.is_some() {
            self.editor_lines = lines;
            self.relayout();
        }
        self.draw();
    }

    /// The row the editor sits on: its own, or the first of the comment's lines it edits in place.
    fn editor_row(&self, composing: &Composing) -> Option<usize> {
        let rows = &self.pr_rows.rows;
        match &composing.inline {
            Some(inline) => rows.iter().position(|&r| r == inline.first).map(|start| start + inline.lines.0),
            None => rows.iter().position(|&r| r == Row::Editor),
        }
    }

    /// How far down the PR the editor's text starts.
    fn editor_top(&self, composing: &Composing) -> Option<f64> {
        let i = self.editor_row(composing)?;
        // A draft's text starts under its heading; a comment edited in place starts where it was; and one
        // with no words yet sits at the bottom of its author's row, above the box's padding if that's its last.
        let editor_h = self.editor_lines as f64 * LINE_H;
        let last = *view::box_rows(&self.pr_rows.rows, i).end() == i;
        let within = match &composing.inline {
            Some(inline) if inline.new => self.pr_rows.h(i) - editor_h - if last { view::BOX_GAP + view::BOX_PAD } else { 0.0 },
            Some(_) => 0.0,
            None => render::BOX_TEXT_Y + LINE_H,
        };
        Some(self.pr_rows.tops[i] + within)
    }

    /// Puts the editor where its text goes, and marks the line its caret is on.
    fn position_editor(&self) {
        let (Some(composing), Screen::Pr(key)) = (&self.composing, &self.screen) else { return };
        let Some(top) = self.editor_top(composing) else { return };
        let top = top - self.pr_views.get(key).map_or(0.0, |v| v.at.scroll) + HEADER_H;
        let x = render::code_x(self.char_w) + view::BOX_PAD;
        let w = self.pr_w() - x - render::PAD - view::BOX_PAD;
        let x = x + self.tree_w();
        let place = |el: &HtmlElement, props: &[(&str, f64)]| {
            for (prop, v) in props {
                let _ = el.style().set_property(prop, &format!("{v}px"));
            }
        };
        place(&self.editor, &[("left", x), ("top", top), ("width", w), ("height", self.editor_lines as f64 * LINE_H)]);
        place(&self.editor_mirror, &[("width", w)]);
        let (start, end, _) = self.caret_span();
        let (from, to) = (self.editor_y(start), self.editor_y(end) + LINE_H);
        // The mark stays under the header, which the canvas it sits on starts below.
        let shown = (top + to).max(HEADER_H) - (top + from).max(HEADER_H);
        place(&self.editor_line, &[("left", x - 4.0), ("top", (top + from).max(HEADER_H)), ("width", w + 8.0), ("height", shown)]);
        let _ = self.editor_line.style().set_property("display", "block");
    }

    /// Delete on a draft removes it; on the title row it drops the verdict.
    fn delete_in_pr(&mut self, key: &str, range: RangeInclusive<usize>) {
        if range.clone().any(|i| matches!(self.pr_rows.rows[i], Row::Reviewer(_))) {
            return self.unrequest_in_pr(key, range);
        }
        let mut drafts: Vec<usize> = range.clone().filter_map(|i| match self.pr_rows.rows[i] {
            Row::Draft(d) => Some(d),
            _ => None,
        }).collect();
        let on_title = matches!(self.pr_rows.rows[*range.start()], Row::Title | Row::Verdict);
        if drafts.is_empty() && !on_title {
            return;
        }
        drafts.sort_unstable_by(|a, b| b.cmp(a));
        let commit = self.head_of(key);
        self.edits.review(key, &commit, |r| {
            drafts.iter().for_each(|&d| {
                r.drafts.remove(d);
            });
            if on_title {
                r.verdict = None;
                r.body.clear();
            }
        });
        self.pr_views.entry(key.to_string()).or_default().at.anchor = None;
        self.changed();
    }

    /// Takes back the review requests in `range` of the unfolded reviewers.
    fn unrequest_in_pr(&mut self, key: &str, range: RangeInclusive<usize>) {
        let entries = self.reviewers(key);
        let names: Vec<String> = range
            .filter_map(|i| match self.pr_rows.rows[i] {
                Row::Reviewer(k) => entries[k].request.clone(),
                _ => None,
            })
            .collect();
        if names.is_empty() {
            self.message = "Only review requests can be taken back".into();
            return;
        }
        names.iter().for_each(|n| self.edits.unrequest(key, n));
        self.pr_views.entry(key.to_string()).or_default().at.anchor = None;
        self.changed();
    }

    /// Opens the command line with the review's verdict, to change it or its message.
    fn edit_verdict(&mut self, key: &str) {
        let review = self.edits.reviews.get(key);
        let command = match review.and_then(|r| r.verdict) {
            Some(Verdict::Approve) => "approve",
            Some(Verdict::RequestChanges) => "request-changes",
            Some(Verdict::Comment) | None => "comment",
        };
        let body = review.map_or("", |r| &r.body);
        self.open_cmd(&format!("{command} {body}"));
    }

    /// The PRs a command acts on: the open one, or in the inbox, the selected ones or the cursor's.
    fn focused_prs(&self) -> Vec<String> {
        match &self.screen {
            Screen::Pr(key) => vec![key.clone()],
            Screen::Inbox if self.no_cursor => Vec::new(),
            Screen::Inbox => {
                let mut keys: Vec<String> = self.inbox_at.range().filter_map(|i| self.notification_at(i)?.key()).collect();
                // A PR that shows in several sections counts once.
                let mut seen = BTreeSet::new();
                keys.retain(|key| seen.insert(key.clone()));
                keys
            }
        }
    }

    /// The first of the PRs a command acts on.
    fn focused_pr(&self) -> Option<String> {
        self.focused_prs().into_iter().next()
    }

    /// What to say a command did to `keys`: "approve o/r#1", or "approve 3 PRs".
    fn did(&mut self, what: &str, keys: &[String]) {
        self.inbox_at.anchor = None;
        self.message = match keys {
            [] => "Open a PR, or put the cursor on one".into(),
            [key] => format!("{what} {key}"),
            _ => format!("{what} {} PRs", keys.len()),
        };
    }

    /// Selects nothing: the cursor hides until a key or a click puts it somewhere.
    fn hide_cursor(&mut self) {
        self.no_cursor = true;
        self.inbox_at.anchor = None;
        if let Screen::Pr(key) = self.screen.clone() {
            self.pr_views.entry(key).or_default().at.anchor = None;
        }
    }

    fn head_of(&self, key: &str) -> String {
        match (self.prs.get(key), self.inbox.summaries.get(key)) {
            (Some(pr), _) => pr.head.clone(),
            (None, Some(s)) => s.head.clone(),
            (None, None) => String::new(),
        }
    }

    /// Sets the verdict and message of the review of each PR the command acts on. Deciding on a PR also marks
    /// its notification done.
    fn set_verdict(&mut self, verdict: Verdict, body: &str) {
        let keys = self.focused_prs();
        if let Some(loading) = keys.iter().find(|key| self.head_of(key).is_empty()) {
            return self.message = format!("Still loading {loading}");
        }
        for key in &keys {
            let commit = self.head_of(key);
            self.edits.review(key, &commit, |r| {
                r.verdict = Some(verdict);
                r.body = body.to_string();
            });
            if let Some(n) = self.inbox.notification_for(key).filter(|n| n.is_notification()) {
                self.edits.done.insert(n.id.clone());
            }
        }
        self.changed();
        self.did(verdict.label(), &keys);
    }

    /// Runs what was typed on the command line.
    fn command(&mut self, line: &str) {
        let name = line.split_whitespace().next().unwrap_or_default();
        let (command, arg) = commands::split(line).unzip();
        // Words after a command that has subcommands are one of them, or a count.
        let words: Vec<&str> = commands::subs(command.map_or("", |c| c.name)).map(|(word, _)| word).collect();
        match (command, arg.flatten()) {
            (None, _) if name.is_empty() => {}
            (None, _) => self.message = format!("Not a command: {name}"),
            (Some(command), Some(arg)) if !words.is_empty() && arg.parse::<usize>().is_err() => self.message = format!("Say {} {}", command.name, words.join(", ")),
            (Some(_), Some(_)) if self.plan.is_some() => self.message = "Close the plan first".into(),
            // A command that a config can hold is kept in yours.
            (Some(command), Some(arg)) if command.action == Action::Section || command.name.ends_with("map") => self.configure(&format!("{} {arg}", command.name)),
            // With nothing after its name, a command does what its key does: one that needs text asks for it.
            (Some(command), None) => self.run(command.action, None),
            (Some(command), Some(arg)) => self.say(command.action, arg),
        }
    }

    /// Runs a command with `arg`, the text typed after its name.
    fn say(&mut self, action: Action, arg: &str) {
        match action {
            Action::Refresh if arg.is_empty() => self.refresh(),
            Action::Refresh => match model::parse_pr(arg) {
                Some(key) => {
                    self.load_summary(&key);
                    self.open_pr(key);
                }
                None => self.message = format!("Not a PR: {arg}"),
            },
            // In a PR, only its edits go.
            Action::Discard => {
                self.message = match &self.screen {
                    Screen::Inbox => {
                        self.edits = Edits::default();
                        "Dropped all edits".into()
                    }
                    Screen::Pr(key) => {
                        self.edits.drop_pr(key);
                        format!("Dropped the edits to {key}")
                    }
                };
                self.changed();
            }
            Action::Approve => self.set_verdict(Verdict::Approve, arg),
            Action::RequestChanges => self.set_verdict(Verdict::RequestChanges, arg),
            // With words, a comment is your review's: on every PR the command acts on.
            Action::Comment if !arg.is_empty() => self.set_verdict(Verdict::Comment, arg),
            Action::Search if !arg.is_empty() => {
                self.search = Some(arg.to_string());
                self.run(Action::SearchNext, None);
            }
            // A title put back the way GitHub has it is no change.
            Action::Retitle => {
                let Some((key, pr)) = self.focused_pr().and_then(|key| Some((key.clone(), self.prs.get(&key)?))) else {
                    return self.message = "Open the PR to change its title".into();
                };
                let (path, title) = (pr.title_path(), arg.trim().to_string());
                match title.as_str() {
                    "" => return self.message = "A PR needs a title".into(),
                    title if title == pr.titled => _ = self.edits.rewrites.remove(&path),
                    _ => _ = self.edits.rewrites.insert(path, model::Rewrite { key, body: title }),
                }
                self.changed();
            }
            Action::Request | Action::Unrequest => {
                let keys = self.focused_prs();
                for (key, who) in keys.iter().flat_map(|key| arg.split_whitespace().map(move |w| (key, w.trim_start_matches('@')))) {
                    if action == Action::Request {
                        self.edits.request(key, who);
                        self.load_images(vec![model::avatar_of(who)]);
                    } else {
                        self.edits.unrequest(key, who);
                    }
                }
                self.changed();
                self.did(commands::of(action).name, &keys);
            }
            Action::Ready | Action::Draft | Action::Merge | Action::Close | Action::Reopen => {
                let keys = self.focused_prs();
                let to = match action {
                    Action::Ready => Transition::Ready,
                    Action::Draft => Transition::Draft,
                    Action::Close => Transition::Close,
                    Action::Reopen => Transition::Reopen,
                    _ => Transition::Merge,
                };
                if let Some(stuck) = keys.iter().find(|key| !self.allows(key, to)) {
                    return self.message = format!("{stuck} can't do that from where it stands");
                }
                // Closing with words says why, in a comment sent first.
                let said = action == Action::Close && !arg.is_empty();
                if let Some(loading) = keys.iter().find(|key| said && self.head_of(key).is_empty()) {
                    return self.message = format!("Still loading {loading}");
                }
                for key in keys.iter().filter(|_| said) {
                    let commit = self.head_of(key);
                    self.edits.review(key, &commit, |r| {
                        r.verdict.get_or_insert(Verdict::Comment);
                        r.body = arg.to_string();
                    });
                }
                keys.iter().for_each(|key| _ = self.edits.transitions.insert(key.clone(), to));
                self.changed();
                self.did(to.verb(), &keys);
            }
            Action::Subscribe | Action::Unsubscribe | Action::Ignore => {
                let keys = self.focused_prs();
                let to = match action {
                    Action::Subscribe => model::Subscription::Subscribed,
                    Action::Unsubscribe => model::Subscription::Unsubscribed,
                    _ => model::Subscription::Ignored,
                };
                keys.iter().for_each(|key| _ = self.edits.subscribe.insert(key.clone(), to));
                self.changed();
                self.did(to.verb(), &keys);
            }
            Action::Folder | Action::FolderAbove | Action::Rename => {
                let place = Some(&self.screen).filter(|s| **s == Screen::Inbox).and_then(|_| self.place(self.inbox_at.row));
                let Some((section, folder, _)) = place else { return self.message = "Folders go in the inbox's search sections".into() };
                let new = arg.trim().to_string();
                let shelf = self.shelves.entry(section.clone()).or_default();
                if new.is_empty() || shelf.folders.iter().any(|f| f.name == new) {
                    return self.message = "Give the folder a name no other folder in the section has".into();
                }
                let at = folder.and_then(|name| shelf.folders.iter().position(|f| f.name == name));
                match (action, at) {
                    (Action::Rename, Some(at)) => shelf.folders[at].name = new.clone(),
                    (Action::Rename, None) => return self.message = "Put the cursor on a folder to rename it".into(),
                    // Below the cursor's folder, or above it. Outside a folder, the new one comes first.
                    (Action::Folder, _) => shelf.folders.insert(at.map_or(0, |at| at + 1), Folder { name: new.clone(), prs: Vec::new() }),
                    _ => shelf.folders.insert(at.unwrap_or(0), Folder { name: new.clone(), prs: Vec::new() }),
                }
                self.changed();
                self.layout_inbox();
                self.move_to_place((section, Some(new), None));
            }
            Action::Keys => match arg {
                "vim" | "standard" => {
                    self.configure(&format!("keys {arg}"));
                    self.message = format!("Using {arg} keys");
                }
                _ => self.message = "Say which: keys vim, or keys standard".into(),
            },
            Action::Hidden => {
                self.show_hidden = !self.show_hidden;
                self.layout_inbox();
            }
            Action::Font | Action::MonoFont | Action::FontSize | Action::Color => self.configure(format!("{} {arg}", commands::of(action).name).trim()),
            // With no name, the next theme.
            Action::Theme => {
                let names = modeline::theme::names();
                let next = names[(names.iter().position(|name| *name == self.theme_name).unwrap_or(0) + 1) % names.len()];
                self.configure(&format!("theme {}", if arg.trim().is_empty() { next } else { arg.trim() }));
                self.message = format!("Theme: {}", self.theme_name);
            }
            Action::Activity | Action::Tree | Action::OwnedOnly | Action::Tabs => {
                let now = match action {
                    Action::Activity => self.activity,
                    Action::Tabs => self.tabs,
                    Action::Tree => self.tree_shown,
                    _ => self.owned_only,
                };
                let name = commands::of(action).name;
                let to = match arg {
                    "" => !now,
                    "on" => true,
                    "off" => false,
                    _ => return self.message = format!("Say {name} on, {name} off, or just {name} to switch"),
                };
                let row = self.pr_rows.rows.get(self.at().row).copied();
                self.configure(&format!("{name} {}", if to { "on" } else { "off" }));
                // Stay on the same row when it's still shown.
                if let Screen::Pr(key) = self.screen.clone() {
                    if let Some(i) = self.pr_rows.rows.iter().position(|r| Some(*r) == row) {
                        self.move_pr(&key, i);
                    }
                }
            }
            Action::Config => self.open_config(),
            Action::Token => {
                save_item(TOKEN_KEY, arg);
                self.token = Some(arg.to_string()).filter(|t| !t.is_empty());
                self.prs.clear();
                self.refresh_all();
            }
            // The rest take a count, like `:down 3`.
            _ => self.run(action, arg.parse().ok()),
        }
    }

    fn open_cmd(&mut self, value: &str) {
        self.cmd.open(Asking::Command, value);
        self.show_matches();
    }

    /// Opens the command line to list the keys that do something here. Typing narrows them down.
    fn open_help(&mut self) {
        self.cmd.open(Asking::Keys, "");
        self.show_matches();
    }

    fn open_search(&mut self) {
        self.cmd.open(Asking::Search, "");
    }

    /// Moves to the `n`th next (or previous) row matching the last search. In a PR it looks through
    /// everything, and unfolds what hides the match.
    fn find(&mut self, forward: bool, n: usize) {
        let Some(query) = self.search.clone() else { return };
        self.highlight = true;
        let not_found = format!("Not found: {query}");
        let Screen::Pr(key) = self.screen.clone() else {
            // Search every section, and folded groups too: the tab the match is in shows, and its group unfolds.
            let (full, _) = view::inbox(&self.sections, &self.inbox.notifications, &BTreeSet::new(), &self.hidden, self.show_hidden, &self.shelves, None);
            let mut texts = self.inbox_texts(&full.rows);
            // As tabs, a section's heading doesn't show, so nothing is found in it.
            for (text, row) in texts.iter_mut().zip(&full.rows) {
                if matches!(row, InboxRow::Group(g) if self.tabs && self.inbox_titles[*g].depth == 0) {
                    text.clear();
                }
            }
            // From the cursor's row, or in a section with no rows, from where its heading would be.
            let here = self.inbox_rows.rows.get(self.inbox_at.row).copied().or(self.top_heading().map(InboxRow::Group));
            let from = full.rows.iter().position(|&r| Some(r) == here).unwrap_or(0);
            let Some(to) = (0..n).try_fold(from, |at, _| view::search(&texts, at, &query, forward)) else {
                self.message = not_found;
                return;
            };
            let over = view::headings_over(&full.rows, &self.inbox_titles, to, None);
            for g in &over {
                self.inbox_folds.remove(&self.inbox_titles[*g].title);
            }
            let tab = over.last().and_then(|section| view::sections(&self.inbox_titles).iter().position(|g| g == section));
            match tab.filter(|&tab| self.tabs && tab != self.inbox_tab) {
                Some(tab) => self.show_tab(tab),
                None => self.layout_inbox(),
            }
            let row = self.inbox_rows.rows.iter().position(|&r| r == full.rows[to]).unwrap_or(0);
            return self.move_inbox(row);
        };
        let (Some(pr), Some(view)) = (self.prs.get(&key), self.pr_views.get(&key)) else { return };
        let all = view::Folds::none(pr);
        let full = self.layout(&key, &all).rows;
        let full_texts = self.texts(&key, &full, &all);
        let texts = self.texts(&key, &self.pr_rows.rows, &view.folds);
        let from = view::place(&self.pr_rows.rows, &texts, view.at.row, &full, &full_texts).unwrap_or(0);
        let Some(to) = (0..n).try_fold(from, |at, _| view::search(&full_texts, at, &query, forward)) else {
            self.message = not_found;
            return;
        };
        // Unfold the file, comment or reviewers the match is in, then its <details> if it's still hidden.
        let folds = &mut self.pr_views.get_mut(&key).unwrap().folds;
        if let Row::File(f) = full[view::outer(&full, to)] {
            folds.files.remove(&f);
        }
        let start = full[*view::box_rows(&full, to).start()];
        folds.boxes.remove(&start);
        folds.reviewers |= matches!(full[to], Row::Reviewer(_));
        let place = |app: &Self| {
            let folds = &app.pr_views[&key].folds;
            view::place(&full, &full_texts, to, &app.pr_rows.rows, &app.texts(&key, &app.pr_rows.rows, folds))
        };
        self.relayout();
        let i = place(self).or_else(|| {
            self.pr_views.get_mut(&key).unwrap().folds.details.insert(start);
            self.relayout();
            place(self)
        });
        self.pr_views.get_mut(&key).unwrap().at.anchor = None;
        self.move_pr(&key, i.unwrap_or(0));
    }

    fn inbox_scene(&self) -> render::InboxScene<'_> {
        render::InboxScene {
            inbox: &self.inbox,
            rows: &self.inbox_anim.rows,
            titles: &self.inbox_titles,
            folded: &self.inbox_folds,
            cursor: (!self.no_cursor).then_some(self.inbox_at.row),
            visual: self.inbox_at.anchor.map(|_| self.inbox_at.range()),
            scroll: self.inbox_anim.scroll,
            edits: &self.edits,
            drop: self.drop,
            live: self.live_rows(|spot| match spot {
                LiveRow::Inbox(row) => Some(*row),
                _ => None,
            }),
            dragged: self.dragging().map(|(from, moved)| {
                // The row shrinks into its pill quickly at first, then settles.
                let since = self.drag_since.map_or(1.0, |since| ((js_sys::Date::now() - since) / SHRINK_MS).min(1.0));
                (from, self.inbox_rows.tops[from] + moved, self.drag_x, 1.0 - (1.0 - since).powi(3))
            }),
            drag_group: self.dragging().map(|(from, _)| self.drag_group(from)).unwrap_or_default(),
            leaving: self.inbox.notifications.iter().filter(|n| self.leaves(n, &self.edits)).map(|n| n.id.clone()).collect(),
            owned: &self.owned,
            needs: &self.needs,
            owned_only: self.owned_only,
            images: &self.images,
            hover_arrow: self.hover_arrow,
            nothing: self.tabs && self.inbox_rows.rows.is_empty() && !self.inbox.notifications.is_empty(),
            tabs: self.tabs_scene(),
        }
    }

    /// The text search looks through in each of the inbox's `rows`: all it shows.
    fn inbox_texts(&self, rows: &[InboxRow]) -> Vec<String> {
        let frame = Frame { theme: &self.theme, size: self.size, dpr: self.dpr * self.scale, char_w: self.char_w, query: None, left: 0.0 };
        let scene = self.inbox_scene();
        rows.iter()
            .map(|row| match row {
                InboxRow::Group(g) => {
                    let heading = &self.inbox_titles[*g];
                    format!("{} {}", render::group_text(heading), heading.source)
                }
                InboxRow::Item(n) => render::item_text(&frame, &scene, *n),
            })
            .collect()
    }

    /// The text search looks through in each of `rows` of PR `key`, laid out with `folds`.
    fn texts(&self, key: &str, rows: &[Row], folds: &view::Folds) -> Vec<String> {
        let Some(pr) = self.prs.get(key) else { return Vec::new() };
        let review = self.edits.reviews.get(key);
        let reviewers = self.reviewers(key);
        let entry = |e: &view::Entry| format!("{}{}", e.name, e.note);
        let measure = |style, scale, c| self.measurer.measure(style, scale, c);
        let text_w = render::box_text_w(self.pr_w(), self.char_w);
        // Each comment box is laid out once, at its first row.
        let mut lines = Vec::new();
        rows.iter()
            .map(|&row| match row {
                Row::Title => {
                    let label = review.map(render::review_label).unwrap_or_default();
                    let pending = self.edits.subscribe.get(key).copied();
                    let subscription = render::subscription_label(pr.subscription.as_deref(), pending);
                    format!("{} {label} {} · {} · {} → {} {subscription}", pr.title, pr.key, pr.author, pr.from, pr.into)
                }
                Row::Reviewers => reviewers.iter().map(entry).collect::<Vec<_>>().join(" "),
                Row::Reviewer(k) => entry(&reviewers[k]),
                Row::Verdict => review.map(|r| format!("Your review · {} {}", r.verdict.map_or("", |v| v.label()), r.body)).unwrap_or_default(),
                Row::Compose => render::COMPOSE.into(),
                Row::File(f) => {
                    let file = &pr.files[f];
                    let yours = if file.mine { "yours" } else { "" };
                    let generated = if file.generated { "generated" } else { "" };
                    format!("{} {generated} {yours} {} +{} −{}", file.shown_path(), file.change(), file.additions, file.deletions)
                }
                Row::NoDiff(f) => pr.files[f].no_diff().into(),
                Row::Outdated(_) => "Outdated comments".into(),
                Row::Hunk(f, h) => view::hunk_text(&pr.files[f], h),
                Row::More(f) => view::more_text(&pr.files[f]),
                Row::Raised(t) => {
                    let (place, rest) = view::raised_text(&pr.threads[t]);
                    format!("{place} {rest}")
                }
                Row::Event(e) => {
                    let e = &pr.events[e];
                    let subject = e.subject.as_ref().map_or("", |s| s.0.as_str());
                    format!("{} {} {subject} {}  {} ago", e.actor, e.action, e.detail, render::age(&e.at))
                }
                Row::Line(f, h, l) => pr.files[f].hunks[h].lines[l].text.clone(),
                Row::Draft(d) => review.map(|r| format!("{} {}", render::draft_label(&r.drafts[d]), r.drafts[d].body)).unwrap_or_default(),
                Row::Thread(_, l) | Row::Note(_, l) => {
                    if l == 0 {
                        lines = view::said(view::comments(pr, row), text_w, &folds.open(row), &measure);
                    }
                    // An author line also shows how long ago they wrote.
                    lines.get(l).map(|(line, by)| {
                        let text: String = line.spans.iter().map(|s| s.text.as_str()).collect();
                        match by.filter(|c| !c.at.is_empty()) {
                            Some(c) => format!("{text}  {} ago", render::age(&c.at)),
                            None => text,
                        }
                    }).unwrap_or_default()
                }
                _ => String::new(),
            })
            .collect()
    }

    /// Copies the selected rows to the clipboard, or `n` rows from the cursor: a PR's or comment's GitHub
    /// link, a file's path, or else the row's text.
    fn yank(&mut self, n: usize) {
        let at = self.at();
        let range = match at.anchor {
            Some(_) => at.range(),
            None => at.row..=at.row + n - 1,
        };
        // In a PR the rows of a unit go together.
        let range = match &self.screen {
            Screen::Pr(_) if *range.end() < self.pr_rows.rows.len() => *self.pr_rows.unit(*range.start()).start()..=*self.pr_rows.unit(*range.end()).end(),
            _ => range,
        };
        let lines: Vec<String> = match self.screen.clone() {
            Screen::Inbox => range
                .filter_map(|i| match *self.inbox_rows.rows.get(i)? {
                    InboxRow::Item(n) => Some(self.inbox.notifications[n].url.clone()),
                    InboxRow::Group(g) => Some(self.inbox_titles[g].title.clone()),
                })
                .collect(),
            Screen::Pr(key) => {
                let Some(pr) = self.prs.get(&key) else { return };
                let folds = &self.pr_views[&key].folds;
                let texts = self.texts(&key, &self.pr_rows.rows, folds);
                let measure = |style, scale, c| self.measurer.measure(style, scale, c);
                let text_w = render::box_text_w(self.pr_w(), self.char_w);
                // A comment's first line, with its author, stands for the comment.
                let comment = |row: Row, l: usize| {
                    let said = view::said(view::comments(pr, row), text_w, &folds.open(row), &measure);
                    said.get(l).and_then(|(_, by)| *by).map(|c| c.url.clone()).filter(|url| !url.is_empty())
                };
                range
                    .filter_map(|i| {
                        let link = match *self.pr_rows.rows.get(i)? {
                            Row::Title => Some(pr.url.clone()),
                            Row::File(f) => Some(pr.files[f].path.clone()),
                            row @ (Row::Thread(_, l) | Row::Note(_, l)) => comment(row, l),
                            _ => None,
                        };
                        link.or_else(|| texts.get(i).cloned())
                    })
                    .collect()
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
        if self.standard {
            return;
        }
        match self.screen.clone() {
            Screen::Inbox => self.inbox_at.anchor = None,
            Screen::Pr(key) => self.pr_views.entry(key).or_default().at.anchor = None,
        }
    }

    fn close_cmd(&mut self) {
        self.cmd.close();
    }

    /// Fills in the next (`step` 1) or previous (-1) match for what was typed, like vim's wildmenu.
    fn complete(&mut self, step: isize) {
        let fresh = self.cmd.completing.is_none().then(|| self.candidates());
        let Some(name) = self.cmd.step(step, || fresh.unwrap_or_default()) else { return };
        let line = self.cmd.value();
        // A command fills the line; a reviewer fills the word being typed.
        let value = match line.split_once(' ') {
            Some(_) if commands::named(&name).is_none() => format!("{}{name}", &line[..line.rfind(' ').map_or(0, |i| i + 1)]),
            _ => name,
        };
        self.cmd.set_value(&value);
        self.show_matches();
    }

    /// What can fill in what's typed: commands, or after :request people and teams, or after :unrequest
    /// the requests there are.
    fn candidates(&self) -> Vec<(String, String)> {
        let line = self.cmd.value();
        if self.cmd.helping() {
            let scope = if self.screen == Screen::Inbox { Scope::Inbox } else { Scope::Pr };
            let typed = line.to_lowercase();
            let fits = |c: &&commands::Command| (c.fits(scope)) && !self.key_of(c.action).is_empty();
            let has = |c: &&commands::Command| [c.name, c.about, &self.key_of(c.action)].iter().any(|text| text.to_lowercase().contains(&typed));
            // The best match is listed last, so the first command is.
            return commands::COMMANDS.iter().rev().filter(fits).filter(has).map(|c| (c.name.to_string(), c.about.to_string())).collect();
        }
        let Some((name, args)) = line.split_once(' ').filter(|(name, _)| commands::subs(name).next().is_none()) else {
            let scope = if self.screen == Screen::Inbox { Scope::Inbox } else { Scope::Pr };
            // With nothing typed, what the menu offers for the cursor's row comes first.
            let here = if line.is_empty() && !self.no_cursor { self.offers(self.at().row) } else { Vec::new() };
            let mut found: Vec<(String, String)> = here.into_iter().map(|(label, action)| (commands::of(action).name.to_string(), label.to_string())).collect();
            for command in commands::matching(&line, scope) {
                if !found.iter().any(|(name, _)| name == command.name) {
                    found.push((command.name.to_string(), command.about.to_string()));
                }
            }
            return found;
        };
        let name = commands::named(name).map_or(name, |c| c.name);
        let word = args.rsplit(' ').next().unwrap_or_default().trim_start_matches('@').to_lowercase();
        let has = |(id, about): &(String, String)| id.to_lowercase().contains(&word) || about.to_lowercase().contains(&word);
        match name {
            "request" => self.people.1.iter().filter(|p| has(p)).cloned().collect(),
            "unrequest" => {
                let key = self.focused_pr().unwrap_or_default();
                let requests = self.reviewers(&key).into_iter().filter_map(|e| e.request);
                requests.map(|r| (r, String::new())).filter(has).collect()
            }
            "theme" => modeline::theme::names().into_iter().map(|name| (name.to_string(), String::new())).filter(has).collect(),
            // A colour's name, then the colour.
            "color" if !args.contains(' ') => modeline::theme::COLORS.iter().map(|name| (name.to_string(), String::new())).filter(has).collect(),
            _ => Vec::new(),
        }
    }

    /// Asks GitHub for people and teams matching the word typed after :request.
    fn look_up_people(&mut self) {
        let line = self.cmd.value();
        let Some(args) = line.strip_prefix("request ") else { return };
        let word = args.rsplit(' ').next().unwrap_or_default().trim_start_matches('@').to_string();
        let (Some(token), Some(key)) = (self.token.clone(), self.focused_pr()) else { return };
        if word.is_empty() || word == self.people.0 {
            return;
        }
        let repo = key.split('#').next().unwrap_or_default().to_string();
        let body = serde_json::json!({ "query": github::people_query(&repo, &word) }).to_string();
        spawn_local(async move {
            let found = api::call(&token, "POST", &format!("{API}/graphql"), Some(&body)).await;
            with_app(|app| {
                // Answers can come back out of order; only the one for what's typed now counts.
                let typed = app.cmd.value();
                if typed.strip_prefix("request ").and_then(|a| a.rsplit(' ').next()).map(|w| w.trim_start_matches('@')) == Some(&word) {
                    app.people = (word, found.map(|json| github::people(&json)).unwrap_or_default());
                    if app.cmd.completing.is_none() {
                        app.show_matches();
                    }
                }
            })
        });
    }

    /// Lists what matches what's typed above the command line, marking the one Tab filled in.
    fn show_matches(&self) {
        let matches = match &self.cmd.completing {
            Some((matches, _)) => matches.clone(),
            None => self.candidates(),
        };
        let line = self.cmd.value();
        let named = commands::split(&line).and_then(|(command, rest)| Some((command, rest?)));
        let usage = named.map(|(command, rest)| page::Usage { name: command.name, args: command.args, about: command.about, at: commands::arg_at(command.args, rest.trim_start()) });
        // After a command that takes people, they're what's listed, each with their picture; teams have none.
        // A listed command shows the keys that run it. Anything else a command takes, like a theme, is just
        // its name.
        let people = named.is_some_and(|(command, _)| matches!(command.action, Action::Request | Action::Unrequest));
        let listed = line.split_once(' ').is_none_or(|(head, _)| commands::subs(head).next().is_some());
        let extra = |name: &str| page::Extra {
            picture: if people && !name.contains('/') { picture(&model::avatar_of(name)) } else { String::new() },
            keys: commands::named(name).filter(|_| listed).map(|c| self.key_of(c.action)).unwrap_or_default(),
        };
        // What Tab would fill in: the rest of the best match's name, or the name itself when what's typed
        // isn't how it starts and a command is still being typed.
        let best = matches.first().filter(|_| self.cmd.completing.is_none() && !line.is_empty()).map(|(name, _)| name.as_str());
        let ghost = page::ghost(line.rsplit(' ').next().unwrap_or_default(), best, !line.contains(' '));
        self.cmd.show(&matches, usage, &ghost, extra);
    }

    /// A click on a listed command runs it. A click on a person fills them in.
    fn pick_match(&mut self, e: &MouseEvent) {
        let Some(name) = page::CommandLine::clicked(e) else { return };
        let line = self.cmd.value();
        match line.rfind(' ') {
            Some(i) if commands::named(&name).is_none() => self.cmd.set_value(&format!("{}{name} ", &line[..=i])),
            _ => {
                self.close_cmd();
                self.command(&name);
            }
        }
        self.draw();
    }

    fn cmd_key(&mut self, e: &KeyboardEvent) {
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
                let sub = line.split_once(' ').is_some_and(|(head, rest)| commands::subs(head).next().is_some() && commands::named(&line).is_none() && rest.parse::<usize>().is_err());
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

    /// What writing from here would send. In a PR, only its edits are written.
    fn to_write(&self) -> Vec<Vec<Op>> {
        let here = |chain: &Vec<Op>| match &self.screen {
            Screen::Inbox => true,
            Screen::Pr(key) => chain.first().and_then(Op::key) == Some(key),
        };
        model::plan(&self.edits, &self.inbox).into_iter().filter(here).collect()
    }

    fn open_plan(&mut self) {
        let chains = self.to_write();
        if chains.is_empty() {
            self.message = if self.screen == Screen::Inbox { "Nothing to write" } else { "Nothing to write for this PR" }.into();
            return;
        }
        let mut ops = Vec::new();
        let chains = chains
            .into_iter()
            .map(|chain| {
                chain
                    .into_iter()
                    .map(|op| {
                        ops.push((self.describe(&op), OpState::Waiting));
                        (ops.len() - 1, op)
                    })
                    .collect()
            })
            .collect();
        self.plan = Some(Plan { ops, chains, started: false, cursor: 0 });
    }

    /// What keys do while the plan is up: move through it, drop an edit from it, go to where an edit was
    /// made, write it, or close it.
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
            Action::Open if closable => self.go_to_planned(),
            Action::Back | Action::Deselect if closable => self.plan = None,
            Action::Command => self.open_cmd(""),
            _ => {}
        }
    }

    /// The call the plan's cursor is on.
    fn planned(&self) -> Option<Op> {
        let plan = self.plan.as_ref()?;
        plan.chains.iter().flatten().find(|(i, _)| *i == plan.cursor).map(|(_, op)| op.clone())
    }

    /// Takes the edit under the plan's cursor back, and shows what's left to write.
    fn drop_planned(&mut self) {
        let (Some(op), Some(cursor)) = (self.planned(), self.plan.take().map(|p| p.cursor)) else { return };
        self.edits.drop_op(&op);
        self.changed();
        self.open_plan();
        if let Some(plan) = &mut self.plan {
            plan.cursor = cursor.min(plan.ops.len() - 1);
        }
    }

    /// Closes the plan and goes to where the edit under its cursor was made.
    fn go_to_planned(&mut self) {
        let Some(op) = self.planned() else { return };
        self.plan = None;
        self.jumps.record((self.screen.clone(), self.at().row));
        let Some(key) = op.key().map(str::to_string) else {
            let Op::Done { id } = &op else { return };
            self.show(Screen::Inbox);
            let row = self.inbox_rows.rows.iter().position(|r| matches!(r, InboxRow::Item(n) if &self.inbox.notifications[*n].id == id));
            return self.move_inbox(row.unwrap_or(0));
        };
        self.open_pr(key.clone());
        let pr = self.prs.get(&key);
        let wrote = |c: &model::Comment, path: &str| c.written.as_ref().is_some_and(|w| w.path == path);
        let row = match &op {
            Op::Resolve { node, .. } => pr.and_then(|pr| pr.threads.iter().position(|t| &t.node == node)).map(|t| Row::Thread(t, 0)),
            Op::Rewrite { path, .. } => pr.and_then(|pr| {
                let note = pr.conversation.iter().position(|c| wrote(c, path)).map(|n| Row::Note(n, 0));
                note.or_else(|| pr.threads.iter().position(|t| t.comments.iter().any(|c| wrote(c, path))).map(|t| Row::Thread(t, 0)))
            }),
            Op::Submit { .. } => Some(Row::Verdict),
            _ => None,
        };
        let row = self.pr_rows.rows.iter().position(|&r| Some(r) == row).unwrap_or(0);
        self.pr_views.entry(key.clone()).or_default().at.anchor = None;
        self.move_pr(&key, row);
    }

    fn describe(&self, op: &Op) -> String {
        // A PR opened by URL has no notification, but its title is known once it's loaded.
        let title = |key: &str| self.inbox.notification_for(key).map(|n| n.title.as_str()).or(self.prs.get(key).map(|p| p.title.as_str())).unwrap_or("");
        match op {
            Op::Submit { key, review } => format!("{}    {key}    {}", render::review_label(review), title(key)),
            Op::Request { key, requests } => format!("{}    {key}    {}", render::requests_label(requests), title(key)),
            Op::Subscribe { key, to, .. } => format!("{}    {key}    {}", to.verb(), title(key)),
            Op::Transition { key, to } => format!("{}    {key}    {}", to.verb(), title(key)),
            Op::Rewrite { key, path, .. } => {
                let what = match () {
                    _ if path.ends_with("/replies") => "reply",
                    _ if path.ends_with("#title") => "title",
                    _ if path.contains("/comments/") || path.contains("/reviews/") => "edit comment",
                    _ => "description",
                };
                format!("{what}    {key}    {}", title(key))
            }
            Op::Resolve { key, to, .. } => format!("{} thread    {key}    {}", if *to { "resolve" } else { "unresolve" }, title(key)),
            Op::Done { id } => {
                let n = self.inbox.notifications.iter().find(|n| &n.id == id);
                let name = n.map(|n| n.key().unwrap_or_else(|| n.repo.clone())).unwrap_or_default();
                format!("done    {name}    {}", n.map_or("", |n| &n.title))
            }
        }
    }

    fn start_write(&mut self) {
        let (Some(token), Some(plan)) = (self.token.clone(), self.plan.as_mut()) else {
            self.message = "No token. Type :token <token>".into();
            self.plan = None;
            return;
        };
        plan.started = true;
        for chain in plan.chains.clone() {
            let token = token.clone();
            let send = move |op: Op| {
                let token = token.clone();
                async move { execute(&token, &op).await }
            };
            spawn_local(modeline::plan::write(chain, send, |i, _, step| with_app(|app| app.step_op(i, step))));
        }
    }

    /// Takes in how one of the plan's calls is going.
    fn step_op(&mut self, i: usize, step: Step<Op>) {
        match step {
            Step::Running => self.set_op(i, OpState::Running),
            Step::Finished(result) => self.finish_op(i, result),
            Step::Skipped => self.set_op(i, OpState::skipped()),
        }
    }

    fn set_op(&mut self, i: usize, state: OpState) {
        if let Some(plan) = &mut self.plan {
            plan.ops[i].1 = state;
        }
        self.after_op();
    }

    /// Folds a call that worked into what we know GitHub has: `result` is the call as it was made. A failed
    /// one stays in the edits.
    fn finish_op(&mut self, i: usize, result: Result<Op, String>) {
        let state = match result {
            Ok(op) => {
                let op = &op;
                match op {
                    Op::Done { id } => {
                        self.edits.done.remove(id);
                        self.inbox.notifications.retain(|n| &n.id != id);
                        self.inbox_changed();
                    }
                    Op::Subscribe { key, to, .. } => {
                        self.edits.subscribe.remove(key);
                        if let Some(pr) = self.prs.get_mut(key) {
                            pr.subscription = Some(to.api().into());
                        }
                    }
                    Op::Transition { key, to } => {
                        self.edits.transitions.remove(key);
                        let (draft, queued, auto) = (*to == Transition::Draft, *to == Transition::Queue, *to == Transition::AutoMerge);
                        let state = |was: &str| match to {
                            Transition::Merge => "MERGED".to_string(),
                            Transition::Close => "CLOSED".to_string(),
                            Transition::Reopen => "OPEN".to_string(),
                            _ => was.to_string(),
                        };
                        if let Some(summary) = self.inbox.summaries.get_mut(key) {
                            summary.draft = if matches!(to, Transition::Draft | Transition::Ready) { draft } else { summary.draft };
                            summary.state = state(&summary.state);
                            summary.queued |= queued;
                            summary.auto_merge |= auto;
                        }
                        if let Some(status) = self.prs.get_mut(key).and_then(|pr| pr.status.as_mut()) {
                            status.draft = if matches!(to, Transition::Draft | Transition::Ready) { draft } else { status.draft };
                            status.state = state(&status.state);
                            status.queued |= queued;
                            status.auto_merge |= auto;
                        }
                    }
                    Op::Rewrite { key, path, .. } => {
                        self.edits.rewrites.remove(path);
                        // Fetch it again to show the text as GitHub has it now.
                        self.prs.remove(key);
                        if self.screen == Screen::Pr(key.clone()) {
                            self.ensure_pr(key);
                        }
                    }
                    Op::Resolve { key, node, to } => {
                        self.edits.resolves.remove(node);
                        if let Some(thread) = self.prs.get_mut(key).and_then(|pr| pr.threads.iter_mut().find(|t| &t.node == node)) {
                            thread.resolved = *to;
                        }
                    }
                    Op::Request { key, requests } => {
                        self.edits.requests.remove(key);
                        if let Some(summary) = self.inbox.summaries.get_mut(key) {
                            summary.apply(requests);
                        }
                    }
                    Op::Submit { key, .. } => {
                        self.edits.reviews.remove(key);
                        // Fetch it again to show the review's comments as GitHub has them.
                        self.prs.remove(key);
                        if self.screen == Screen::Pr(key.clone()) {
                            self.ensure_pr(key);
                        }
                    }
                }
                // Rows this write took out of their search go now, without asking GitHub again.
                let written = match op {
                    Op::Request { key, requests } => Edits { requests: [(key.clone(), requests.clone())].into(), ..Edits::default() },
                    Op::Submit { key, review } => Edits { reviews: [(key.clone(), review.clone())].into(), ..Edits::default() },
                    Op::Transition { key, to } => Edits { transitions: [(key.clone(), *to)].into(), ..Edits::default() },
                    _ => Edits::default(),
                };
                let gone: BTreeSet<String> = self.inbox.notifications.iter().filter(|n| self.leaves(n, &written)).map(|n| n.id.clone()).collect();
                if !gone.is_empty() {
                    self.inbox.notifications.retain(|n| !gone.contains(&n.id));
                    self.inbox_changed();
                }
                // What's written can't be undone, so history starts over from here.
                self.history = History::new((self.edits.clone(), self.hidden.clone(), self.shelves.clone(), self.dealt.clone()));
                self.persist();
                self.relayout();
                OpState::Done
            }
            Err(e) => OpState::Failed(e),
        };
        self.set_op(i, state);
    }

    fn after_op(&mut self) {
        if let Some(written) = self.plan.as_ref().and_then(Plan::all_written) {
            self.message = format!("Wrote {written} changes");
            self.plan = None;
        }
        self.draw();
    }

    fn time_travel(&mut self, step: fn(&mut History<Undoable>) -> Option<Undoable>) {
        let key = match &self.screen {
            Screen::Pr(key) => key.clone(),
            Screen::Inbox => String::new(),
        };
        let was = self.dealt_rows(&key);
        if let Some((edits, hidden, shelves, dealt)) = step(&mut self.history) {
            self.edits = edits;
            self.hidden = hidden;
            self.shelves = shelves;
            self.dealt = dealt;
            // What's dealt with is folded, so what stops being dealt with unfolds, and the other way round.
            let now = self.dealt_rows(&key);
            let folds = &mut self.pr_views.entry(key).or_default().folds;
            for &row in was.symmetric_difference(&now) {
                folds.apply(&[row], 0..=0, true, if now.contains(&row) { view::FoldTo::Close } else { view::FoldTo::Open });
            }
            self.persist();
            self.layout_inbox();
            self.relayout();
        }
    }

    /// Call after every edit.
    fn changed(&mut self) {
        self.history.record(&(self.edits.clone(), self.hidden.clone(), self.shelves.clone(), self.dealt.clone()));
        self.persist();
        self.relayout();
    }

    /// Saves your edits, hidden PRs and how you've arranged each section.
    fn persist(&self) {
        if let Ok(json) = serde_json::to_string(&self.edits) {
            save_item(EDITS_KEY, &json);
        }
        if let Ok(json) = serde_json::to_string(&self.hidden) {
            save_item(HIDDEN_KEY, &json);
        }
        if let Ok(json) = serde_json::to_string(&self.shelves) {
            save_item(SHELVES_KEY, &json);
        }
        if let Ok(json) = serde_json::to_string(&self.dealt) {
            save_item(DEALT_KEY, &json);
        }
    }

    /// Rebuilds the open PR's rows, keeping the cursor in range.
    fn relayout(&mut self) {
        let Screen::Pr(key) = self.screen.clone() else { return };
        // The description shows as you've edited it.
        if let Some(pr) = self.prs.get_mut(&key) {
            let rewrites = &self.edits.rewrites;
            pr.apply(|path| rewrites.get(path).map(|r| r.body.as_str()), &self.inbox.me.login);
            let resolves = &self.edits.resolves;
            pr.settle(|node| resolves.get(node).map(|r| r.to));
        }
        let folds = self.pr_views.entry(key.clone()).or_default().folds.clone();
        self.pr_rows = self.layout(&key, &folds);
        let view = self.pr_views.entry(key).or_default();
        let last = self.pr_rows.rows.len().saturating_sub(1);
        view.at.row = view.at.row.min(last);
        view.at.anchor = view.at.anchor.filter(|&a| a <= last);
    }

    /// The rows of PR `key` with `folds`.
    fn layout(&self, key: &str, folds: &view::Folds) -> Rows<Row> {
        let Some(pr) = self.prs.get(key) else { return Rows::default() };
        let drafts = self.edits.reviews.get(key).map_or(&[][..], |r| &r.drafts);
        let slot = self.composing.as_ref().filter(|c| c.key == key).map(|c| view::Slot {
            draft: c.draft.as_ref(),
            replaces: c.replaces,
            lines: self.editor_lines,
            inline: c.inline.as_ref().filter(|i| !i.new).map(|i| (i.first, i.lines.0, i.lines.1)),
            below: c.inline.as_ref().filter(|i| i.new).map(|i| (i.first, i.lines.0)),
        });
        let review = self.edits.reviews.get(key);
        let verdict = review.filter(|r| r.verdict.is_some()).map(|r| r.body.as_str());
        let measure = |style, scale, c| self.measurer.measure(style, scale, c);
        let fit = view::Fit { cols: render::code_cols(self.pr_w(), self.char_w), text_w: render::box_text_w(self.pr_w(), self.char_w), measure: &measure };
        let reviewers = self.reviewers(key);
        let folds = view::Folds { activity: self.activity, ..folds.clone() };
        view::pr(pr, drafts, verdict, &folds, slot.as_ref(), &fit, self.owned_only, Some(&reviewers))
    }

    /// A picture arrived: comments make the room it needs, now that its size is known.
    fn image_loaded(&mut self) {
        let sizes = self.images.iter().filter_map(|(url, img)| Some((url, render::natural(img)?)));
        if sizes.filter(|(url, size)| markdown::know_size(url, *size)).count() > 0 {
            self.relayout();
        }
        self.draw();
    }

    /// Starts loading pictures (profiles and comment images) not yet loaded. Each redraws the screen when it arrives.
    fn load_images(&mut self, urls: impl IntoIterator<Item = String>) {
        for url in urls {
            if !url.is_empty() && !self.images.contains_key(&url) {
                let img = HtmlImageElement::new().unwrap();
                img.set_onload(Some(&self.redraw));
                img.set_src(&picture(&url));
                self.images.insert(url, img);
            }
        }
    }

    /// Rebuilds the inbox's rows and owned-file counts, keeping the cursor on the same notification.
    fn inbox_changed(&mut self) {
        // Rows are matched by position, which a refresh reshuffles.
        self.snap = true;
        let rules: HashMap<&str, Vec<owners::Rule>> =
            self.inbox.codeowners.iter().map(|(repo, text)| (repo.as_str(), owners::parse(text))).collect();
        let me = &self.inbox.me;
        self.owned = self
            .inbox
            .summaries
            .iter()
            .map(|(key, s)| {
                let rules = rules.get(key.split('#').next().unwrap_or_default()).map_or(&[][..], |r| r);
                let mine = s.changes.iter().filter(|c| owners::is_mine(rules, &c.path, &me.login, &me.teams));
                let owned = mine.fold(Owned::default(), |o, c| Owned {
                    files: o.files + 1,
                    additions: o.additions + c.additions,
                    deletions: o.deletions + c.deletions,
                });
                (key.clone(), owned)
            })
            .collect();
        self.needs = self
            .inbox
            .summaries
            .iter()
            .map(|(key, s)| {
                let rules = rules.get(key.split('#').next().unwrap_or_default()).map_or(&[][..], |r| r);
                (key.clone(), owners::needs(rules, s.changes.iter().map(|c| c.path.as_str()), &s.approvers()))
            })
            .collect();
        let reviewers = self.inbox.summaries.values().flat_map(|s| s.requested.iter().map(|r| &r.avatar).chain(s.reviews.iter().map(|r| &r.avatar)));
        let asked = self.edits.requests.values().flat_map(|r| &r.add).map(|name| model::avatar_of(name));
        let me = std::iter::once(model::avatar_of(&self.inbox.me.login));
        let owners: Vec<String> = self.needs.values().flatten().flat_map(|n| &n.owners).map(|o| model::avatar_of(o.trim_start_matches('@'))).collect();
        let issue_authors = self.inbox.issue_authors.values().map(|a| a.avatar.clone());
        let urls: Vec<String> =
            self.inbox.summaries.values().map(|s| s.avatar.clone()).chain(reviewers.cloned()).chain(asked).chain(me).chain(owners).chain(issue_authors).collect();
        self.load_images(urls);
        self.layout_inbox();
        if let Ok(json) = serde_json::to_string(&self.inbox) {
            save_item(INBOX_KEY, &json);
        }
    }

    /// The one section the inbox shows, when its sections are tabs.
    fn only(&self) -> Option<usize> {
        self.tabs.then_some(self.inbox_tab)
    }

    fn inbox_top(&self) -> f64 {
        inbox_top(self.tabs)
    }

    /// The heading of the section whose tab shows: its rows have none among them.
    fn top_heading(&self) -> Option<usize> {
        view::sections(&self.inbox_titles).get(self.only()?).copied()
    }

    /// What inbox row `row` is, to find it again.
    fn row_name(&self, row: usize) -> Option<RowName> {
        Some(match *self.inbox_rows.rows.get(row)? {
            InboxRow::Item(n) => (false, self.inbox.notifications[n].id.clone()),
            InboxRow::Group(g) => (true, self.inbox_titles[g].title.clone()),
        })
    }

    /// The inbox row that's `name`, if it shows.
    fn row_named(&self, name: &RowName) -> Option<usize> {
        self.inbox_rows.rows.iter().position(|row| match *row {
            InboxRow::Item(n) => !name.0 && self.inbox.notifications[n].id == name.1,
            InboxRow::Group(g) => name.0 && self.inbox_titles[g].title == name.1,
        })
    }

    /// Shows inbox section `tab`, with the cursor and the scroll where they were when it last showed. A row
    /// that has gone leaves the cursor at the same place down the rows.
    fn show_tab(&mut self, tab: usize) {
        if let Some((title, _)) = self.tab_labels.get(self.inbox_tab) {
            self.tabs_at.insert(title.clone(), (self.inbox_at.row, self.inbox_at.scroll, self.row_name(self.inbox_at.row)));
        }
        self.inbox_tab = tab;
        self.inbox_at = Cursor::default();
        self.layout_inbox();
        let (row, scroll, name) = self.tab_labels.get(self.inbox_tab).and_then(|(title, _)| self.tabs_at.get(title)).cloned().unwrap_or_default();
        let row = name.and_then(|name| self.row_named(&name)).unwrap_or(row).min(self.inbox_rows.rows.len().saturating_sub(1));
        self.inbox_at.scroll = scroll.min((self.inbox_rows.height - self.size.1 + STATUS_H).max(0.0));
        self.move_inbox(row);
        self.strip.reveal(self.inbox_tab);
        self.snap = true;
    }

    /// Moves section `tab`'s tab `by` places along the strip, by moving its line in the config.
    fn move_section(&mut self, tab: usize, by: isize) {
        match self.sections.get(tab).map(|section| section.title.clone()) {
            Some(title) => self.set_config(rc::moved(&self.rc, &title, by)),
            None => self.message = "The hidden PRs come last".into(),
        }
    }

    /// Opens the command line on the showing section's line of the config, to change its search.
    fn edit_section(&mut self) {
        let Some(section) = self.sections.get(self.inbox_tab) else { return self.message = "The hidden PRs aren't a search".into() };
        let search = match &section.source {
            rc::Source::Search(search) => search,
            rc::Source::Notifications => "notifications",
        };
        self.open_cmd(&format!("section \"{}\" {search}", section.title));
    }

    /// Lays out the inbox's rows again, keeping the cursor on the same notification or heading, and its tabs.
    fn layout_inbox(&mut self) {
        let was = self.row_name(self.inbox_at.row);
        self.inbox_tab = self.inbox_tab.min((self.sections.len() + self.show_hidden as usize).saturating_sub(1));
        (self.inbox_rows, self.inbox_titles) = view::inbox(&self.sections, &self.inbox.notifications, &self.inbox_folds, &self.hidden, self.show_hidden, &self.shelves, self.only());
        let row = was.and_then(|name| self.row_named(&name)).unwrap_or(self.inbox_at.row.min(self.inbox_rows.rows.len().saturating_sub(1)));
        self.inbox_at.anchor = None;
        self.inbox_at.row = row;
        reveal(&self.inbox_rows, &mut self.inbox_at, inbox_top(self.tabs), self.size.1 - STATUS_H, ITEM_H);
        // Each section is a tab, with the showing one's search as the strip's filter text.
        self.tab_labels = view::sections(&self.inbox_titles).into_iter().map(|g| (self.inbox_titles[g].title.clone(), self.inbox_titles[g].count)).collect();
        // The tab that shows is remembered, for the next time the page loads.
        if let Some((title, _)) = self.tab_labels.get(self.inbox_tab).filter(|(title, _)| Some(title) != self.tab_saved.as_ref()) {
            save_item(TAB_KEY, title);
            self.tab_saved = Some(title.clone());
        }
        let measure = |style, scale, c| self.measurer.measure(style, scale, c);
        self.strip.lay_out(&self.tab_labels, self.size.0, &measure);
    }

    /// Fetches what's on screen again: in a PR, only it.
    fn refresh(&mut self) {
        match self.screen.clone() {
            Screen::Pr(key) => {
                self.stale.insert(key.clone());
                self.ensure_pr(&key);
            }
            Screen::Inbox => self.refresh_all(),
        }
    }

    fn refresh_all(&mut self) {
        let Some(token) = self.token.clone() else { return };
        let searches: Vec<(usize, String)> = self
            .sections
            .iter()
            .enumerate()
            .filter_map(|(i, s)| match &s.source {
                rc::Source::Search(q) => Some((i, q.clone())),
                rc::Source::Notifications => None,
            })
            .collect();
        // Every PR is fetched again when it's next shown.
        self.stale.extend(self.prs.keys().cloned());
        if !self.loading.insert("inbox".into()) {
            return;
        }
        self.progress = Some(("asking for your notifications and searches".into(), 0.05));
        spawn_local(async move {
            // The rows come first, and show at once. Each PR's stats follow, and fill in as they arrive.
            let (me, notifications) = match list_inbox(&token, &searches).await {
                Ok(listed) => listed,
                Err(e) => {
                    return with_app(|app| {
                        app.loading.remove("inbox");
                        app.progress = None;
                        app.message = format!("Couldn't refresh: {e}");
                        app.draw();
                    })
                }
            };
            let mut prs: Vec<(String, u64)> = notifications.iter().filter_map(|n| Some((n.repo.clone(), n.pr?))).collect();
            prs.sort();
            prs.dedup();
            let mut repos: Vec<String> = prs.iter().map(|(repo, _)| repo.clone()).collect();
            repos.dedup();
            let mut issues: Vec<(String, u64)> = notifications.iter().filter_map(|n| Some((n.repo.clone(), n.issue?))).collect();
            issues.sort();
            issues.dedup();
            // Every chunk is sent before any is waited on. The first also fetches CODEOWNERS.
            let graphql = format!("{API}/graphql");
            let calls: Vec<_> = prs
                .chunks(SUMMARY_CHUNK)
                .enumerate()
                .map(|(i, chunk)| {
                    let repos = if i == 0 { repos.clone() } else { Vec::new() };
                    let body = serde_json::json!({ "query": github::summary_query(chunk, &repos) }).to_string();
                    (chunk.to_vec(), repos, api::call(&token, "POST", &graphql, Some(&body)))
                })
                .collect();
            let issue_body = serde_json::json!({ "query": github::issues_query(&issues) }).to_string();
            let issue_call = (!issues.is_empty()).then(|| api::call(&token, "POST", &graphql, Some(&issue_body)));
            let steps = calls.len() as f64 + 1.0;
            with_app(|app| {
                app.inbox.me = me;
                app.inbox.notifications = notifications;
                app.progress = Some((format!("fetching {} PRs", prs.len()), 1.0 / steps));
                app.inbox_changed();
                app.draw();
            });
            let mut fetched = 0;
            for (k, (chunk, repos, call)) in calls.into_iter().enumerate() {
                let result = call.await.and_then(|json| github::summaries(&json, &chunk, &repos));
                fetched += chunk.len();
                with_app(|app| {
                    match result {
                        Ok((summaries, codeowners)) => {
                            app.inbox.summaries.extend(summaries);
                            app.inbox.codeowners.extend(codeowners);
                            app.inbox_changed();
                        }
                        Err(e) => app.message = format!("Couldn't refresh some PRs: {e}"),
                    }
                    app.progress = Some((format!("fetched {fetched} of {} PRs", prs.len()), (k as f64 + 2.0) / steps));
                    app.draw();
                });
            }
            // Issue authors are only shown, so the inbox does without them if asking fails.
            let issue_authors = match issue_call {
                Some(call) => call.await.map(|json| github::issue_authors(&json, &issues)).unwrap_or_default(),
                None => Vec::new(),
            };
            with_app(|app| {
                app.loading.remove("inbox");
                app.progress = None;
                app.inbox.issue_authors = issue_authors.into_iter().collect();
                // Stats stay only for PRs that are listed, or open from their URL.
                let listed: BTreeSet<String> = app.inbox.notifications.iter().filter_map(|n| n.key()).collect();
                let prs = &app.prs;
                app.inbox.summaries.retain(|key, _| listed.contains(key) || prs.contains_key(key));
                // What's left the inbox has nothing more to deal with.
                app.dealt.retain(|key, _| app.inbox.summaries.contains_key(key));
                model::prune(&mut app.edits, &app.inbox);
                app.persist();
                app.inbox_changed();
                app.fetch_ahead(app.inbox_at.row);
                app.draw();
            })
        });
    }

    /// Fetches a PR's diff and comments, unless we have them or they're on the way.
    fn ensure_pr(&mut self, key: &str) {
        let Some(token) = self.token.clone() else { return };
        let fresh = self.prs.contains_key(key) && !self.stale.contains(key);
        if fresh || !self.loading.insert(key.to_string()) {
            return;
        }
        let key = key.to_string();
        let Some((repo, number)) = key.split_once('#') else { return };
        let base = format!("{API}/repos/{repo}/pulls/{number}");
        let issue = format!("{API}/repos/{repo}/issues/{number}");
        let attributes = format!("{API}/repos/{repo}/contents/.gitattributes?ref=refs/pull/{number}/head");
        let timeline = serde_json::json!({ "query": github::timeline_query(repo, number) }).to_string();
        spawn_local(async move {
            let info = api::get(&token, &base, api::FULL);
            let events = api::call(&token, "POST", &format!("{API}/graphql"), Some(&timeline));
            // All seven are asked for before any is waited on.
            let files = api::pages(&token, &format!("{base}/files?per_page=100"), 100, 30, api::JSON);
            let comments = api::pages(&token, &format!("{base}/comments?per_page=100"), 100, 10, api::FULL);
            let issue_comments = api::pages(&token, &format!("{issue}/comments?per_page=100"), 100, 10, api::FULL);
            let reviews = api::pages(&token, &format!("{base}/reviews?per_page=100"), 100, 10, api::FULL);
            let attributes = api::raw(&token, &attributes);
            let (files, comments, issue_comments, reviews) = (files.await, comments.await, issue_comments.await, reviews.await);
            let info = info.await;
            // A repo without the file marks nothing as generated.
            let attributes = attributes.await.unwrap_or_default();
            let timeline = events.await;
            let subscription = timeline.as_deref().ok().and_then(github::subscription);
            let status = timeline.as_deref().ok().and_then(github::status);
            let resolved = timeline.as_deref().map(github::resolved).unwrap_or_default();
            let events = timeline.and_then(|json| github::events(&json));
            with_app(|app| {
                app.loading.remove(&key);
                app.stale.remove(&key);
                let repo = key.split('#').next().unwrap_or_default();
                let rules = owners::parse(app.inbox.codeowners.get(repo).map_or("", |s| s));
                let me = &app.inbox.me;
                let owner = github::Owner { rules: &rules, login: &me.login, teams: &me.teams };
                match (|| github::pr(&key, &info?, &files?, &comments?, &issue_comments?, &reviews?, &owner))() {
                    Ok(mut pr) => {
                        pr.subscription = subscription;
                        pr.files.iter_mut().for_each(|f| f.generated = attributes::generated(&attributes, &f.path));
                        pr.status = status;
                        for (id, node, resolved) in resolved {
                            if let Some(thread) = pr.threads.iter_mut().find(|t| t.id == id) {
                                (thread.node, thread.resolved) = (node, resolved);
                            }
                        }
                        // The PR still shows without its timeline's other events.
                        match events {
                            Ok(events) => pr.events = events,
                            Err(e) => app.message = format!("Couldn't load the timeline: {e}"),
                        }
                        let threads = pr.threads.iter().flat_map(|t| &t.comments);
                        let author = model::avatar_of(&pr.author);
                        let actors = pr.events.iter().flat_map(|e| std::iter::once(e.avatar.clone()).chain(e.subject.iter().map(|s| s.1.clone())));
                        let comments: Vec<&model::Comment> = pr.conversation.iter().chain(threads).collect();
                        let measure = |style, scale, c| app.measurer.measure(style, scale, c);
                        let pictures = comments.iter().flat_map(|c| markdown::lines(&c.body, 1000.0, &|_| true, &measure)).filter_map(|l| Some(l.image?.url));
                        let urls: Vec<String> = comments.iter().map(|c| c.avatar.clone()).chain([author]).chain(actors).chain(pictures).collect();
                        app.load_images(urls);
                        let generated = (0..pr.files.len()).filter(|&f| pr.files[f].generated);
                        // Generated files start folded away, the first time the PR shows.
                        let generated: Vec<usize> = generated.filter(|_| !app.prs.contains_key(&key)).collect();
                        app.prs.insert(key.clone(), pr);
                        // So does what you've dealt with.
                        let dealt = app.dealt_rows(&key);
                        let folds = &mut app.pr_views.entry(key.clone()).or_default().folds;
                        folds.files.extend(generated);
                        dealt.iter().for_each(|&row| folds.apply(&[row], 0..=0, true, view::FoldTo::Close));
                        app.snap = true;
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

    /// Makes `text` your config, if it reads, and does what it says.
    fn set_config(&mut self, text: String) {
        match read_rc(&text) {
            Ok(read) => {
                save_item(RC_KEY, &text);
                self.rc = text;
                self.apply(read);
            }
            Err(e) => self.message = e,
        }
    }

    /// Does what a config says. New sections are searched for.
    fn apply(&mut self, (config, keymap): (rc::Rc, (Keymap, Keymap))) {
        let searches = config.sections != self.sections;
        // Sections that only changed places keep what they found, under their new numbers.
        let places: Vec<Option<usize>> = self.sections.iter().map(|old| config.sections.iter().position(|section| section == old)).collect();
        let reordered = config.sections.len() == self.sections.len() && places.iter().all(Option::is_some);
        if reordered {
            self.inbox.notifications.iter_mut().for_each(|n| n.section = n.section.and_then(|s| places[s]));
        }
        // The tab that shows is the one for a section that's new, or else the one that showed.
        let showing = self.sections.get(self.inbox_tab).map(|section| section.title.clone());
        let added = config.sections.iter().position(|section| !self.sections.iter().any(|old| old.title == section.title));
        let shown = config.sections.iter().position(|section| Some(&section.title) == showing.as_ref());
        self.inbox_tab = added.or(shown).unwrap_or(self.inbox_tab);
        self.keymap = keymap;
        self.standard = config.standard;
        self.sections = config.sections;
        self.activity = config.activity;
        self.tree_shown = config.tree;
        self.tabs = config.tabs;
        (self.theme_name, self.colors) = (config.theme, config.colors);
        self.retheme();
        self.tree_focus &= config.tree;
        self.owned_only = config.owned_only;
        self.set_fonts(&config.font, &config.mono_font, config.font_size);
        self.label_buttons();
        self.layout_inbox();
        self.strip.reveal(self.inbox_tab);
        self.relayout();
        if searches && !reordered {
            self.refresh_all();
        }
    }

    fn open_config(&mut self) {
        self.panel.open("Config", &self.rc, &rc::paint);
    }

    fn close_config(&mut self) {
        self.panel.close();
        let _ = self.canvas.focus();
    }

    /// Keeps the config the panel holds, if it reads. An empty one is the usual one.
    fn save_config(&mut self) {
        let text = Some(self.panel.value()).filter(|text| !text.trim().is_empty()).unwrap_or(rc::DEFAULT.to_string());
        match read_rc(&text) {
            Ok(read) => {
                save_item(RC_KEY, &text);
                self.rc = text;
                self.apply(read);
                self.close_config();
                self.draw();
            }
            Err(err) => self.panel.fail(&err, &rc::paint),
        }
    }

    /// Does what a key or button of the config's panel asks for.
    fn ask_config(&mut self, ask: Option<page::Ask>) {
        match ask {
            Some(page::Ask::Save) => self.save_config(),
            Some(page::Ask::Close) => self.close_config(),
            None => {}
        }
    }

    /// What the menu offers for row `i` of the screen: what can be done there, each with its label.
    fn offers(&self, i: usize) -> Vec<(&'static str, Action)> {
        let target = match &self.screen {
            Screen::Inbox => match (self.inbox_rows.rows.get(i), self.place(i), self.notification_at(i)) {
                (None, ..) => return Vec::new(),
                (Some(InboxRow::Group(_)), Some((_, Some(_), _)), _) => menu::Target::Folder,
                (Some(InboxRow::Group(_)), Some(_), _) => menu::Target::Section,
                (Some(InboxRow::Group(_)), None, _) => menu::Target::Group,
                (_, _, Some(note)) if note.pr.is_none() => menu::Target::InboxOther,
                (_, _, Some(note)) if note.key().is_some_and(|key| self.hidden.contains(&key)) => menu::Target::Hidden,
                (_, _, note) => menu::Target::InboxPr { notification: note.is_some_and(|n| n.is_notification()) },
            },
            Screen::Pr(key) => match self.pr_rows.rows.get(i) {
                None => return Vec::new(),
                Some(Row::Title) => menu::Target::Title,
                Some(Row::Reviewers | Row::Reviewer(_)) => menu::Target::Reviewers { any: !self.reviewers(key).is_empty() },
                Some(Row::Line(..)) => menu::Target::Line,
                Some(&row @ (Row::Thread(_, l) | Row::Note(_, l))) => {
                    let resolved = match row {
                        Row::Thread(t, _) => self.prs.get(key).and_then(|pr| pr.threads[t].comments.first()).map(|c| c.resolved),
                        _ => None,
                    };
                    let dealt = self.dealt_rows(key).contains(&view::object_of(&self.pr_rows.rows, i));
                    menu::Target::Comment { editable: self.written(key, row, l).is_some(), resolved, dealt }
                }
                Some(&Row::Raised(t)) => menu::Target::Raised { resolved: self.prs.get(key).and_then(|pr| pr.threads[t].comments.first()).is_some_and(|c| c.resolved) },
                Some(row @ Row::File(_)) => menu::Target::File { dealt: self.dealt_rows(key).contains(row) },
                Some(Row::Draft(_)) => menu::Target::Draft,
                Some(_) => menu::Target::Other,
            },
        };
        let changes: Vec<Transition> = match self.focused_pr() {
            Some(key) => Transition::ALL.into_iter().filter(|to| self.allows(&key, *to)).collect(),
            None => Vec::new(),
        };
        menu::items(target, self.register.is_some(), &changes)
    }

    /// Opens the right-click menu for the row under the mouse. The cursor moves there, unless it's in the
    /// selection, which the menu then acts on.
    fn open_menu(&mut self, e: &MouseEvent) {
        e.prevent_default();
        let (x, y) = (self.mouse(e).0, self.mouse(e).1);
        let (left, top) = (e.client_x() as f64 / self.scale, e.client_y() as f64 / self.scale);
        let selected = |at: &Cursor, i: usize| at.anchor.is_some() && at.range().contains(&i);
        // On the strip, the menu is for the tab under the mouse, which shows.
        if self.screen == Screen::Inbox && self.tabs && y < view::TABS_H {
            let Some(Strip::Tab(tab)) = self.strip.bar.at(x, y) else { return };
            self.show_tab(tab);
            let lines = menu::tab_items().into_iter().map(|(label, pick)| page::Item { heading: "", label: label.to_string(), hint: self.hint_of(pick), pick }).collect();
            self.menu.open(lines, (left, top), (self.size.0 - 220.0, HEADER_H + self.size.1));
            return self.draw();
        }
        let i = match self.screen.clone() {
            Screen::Inbox => {
                let i = self.inbox_rows.first_below(y + self.inbox_at.scroll);
                if i >= self.inbox_rows.rows.len() || y < self.inbox_top() || y + self.inbox_at.scroll >= self.inbox_rows.height {
                    return;
                }
                self.no_cursor = false;
                if !selected(&self.inbox_at, i) {
                    self.inbox_at.anchor = None;
                    self.move_inbox(i);
                }
                i
            }
            // In the file tree, the menu is for the row under the mouse, or the selection it's in.
            Screen::Pr(key) if self.tree_hit(&key, x, y).is_some() => {
                let Some(i) = self.tree_hit(&key, x, y) else { return };
                self.no_cursor = false;
                self.focus_tree(true);
                if !self.tree_selected(&key).contains(&i) || self.pr_views.get(&key).is_some_and(|view| view.tree.anchor.is_none()) {
                    let tree = &mut self.pr_views.get_mut(&key).unwrap().tree;
                    (tree.anchor, tree.row) = (None, i);
                }
                self.sync_tree();
                let lines = self.tree_offers(&key).into_iter().map(|(label, pick)| page::Item { heading: "", label: label.to_string(), hint: self.hint_of(pick), pick }).collect();
                self.menu.open(lines, (left, top), (self.size.0 - 220.0, HEADER_H + self.size.1));
                return self.draw();
            }
            Screen::Pr(key) => {
                let i = match self.pr_hit(&key, x, y) {
                    Some(Hit::Fold(i) | Hit::Arrow(i) | Hit::Details(i) | Hit::Expand(i) | Hit::Link(i, _) | Hit::Image(i) | Hit::Row(i)) => i,
                    None => return,
                };
                self.no_cursor = false;
                if !self.pr_views.get(&key).is_some_and(|view| selected(&view.at, i)) {
                    self.select(&key, i, false);
                }
                i
            }
        };
        let items = self.offers(i);
        if items.is_empty() {
            self.close_menu();
            return self.draw();
        }
        let lines = items.into_iter().map(|(label, pick)| page::Item { heading: "", label: label.to_string(), hint: self.hint_of(pick), pick }).collect();
        self.menu.open(lines, (left, top), (self.size.0 - 220.0, HEADER_H + self.size.1));
        self.draw();
    }

    fn close_menu(&mut self) {
        self.menu.close();
    }

    /// Does what the clicked menu item says.
    fn pick_menu(&mut self, e: &MouseEvent) {
        if let Some(action) = self.menu.pick(e) {
            self.run(action, None);
        }
        self.draw();
    }

    fn click(&mut self, e: &MouseEvent) {
        self.close_menu();
        // A click selects what it lands on, or nothing when it lands on nothing.
        self.no_cursor = false;
        // The mouse's other buttons are the browser's: back and forward go through its history, which the
        // page follows.
        if e.button() != 0 {
            return;
        }
        if self.zoom.is_some() {
            self.zoom_out();
            return self.draw();
        }
        // While the plan is up, a click picks one of its calls.
        let mouse = self.mouse(e);
        if let Some(plan) = &mut self.plan {
            if let Some(i) = render::plan_hit(self.size, plan.ops.len(), plan.cursor, mouse) {
                plan.cursor = i;
            }
            let at = (false, plan.cursor);
            self.opening = self.doubled(e, at);
            return self.draw();
        }
        let y = self.mouse(e).1;
        match self.screen.clone() {
            // On the strip, every click on a tab shows its section and picks the tab up, to move it; the button
            // after the tabs adds a section; and a double click on the search edits it.
            Screen::Inbox if self.tabs && y < view::TABS_H => match self.strip.press(mouse.0, y) {
                Some(Strip::Tab(tab)) => {
                    self.show_tab(tab);
                    self.pressed = None;
                }
                Some(Strip::Plus) => {
                    // Keeps the keyboard in the command line it opens.
                    e.prevent_default();
                    self.pressed = None;
                    self.open_cmd("section ");
                }
                Some(Strip::Filter) => {
                    if self.doubled(e, (true, usize::MAX)) {
                        e.prevent_default();
                        self.edit_section();
                    }
                }
                _ => self.pressed = None,
            },
            Screen::Inbox => {
                let row = self.inbox_rows.first_below(y + self.inbox_at.scroll);
                // Below the last row is empty space.
                if row < self.inbox_rows.rows.len() && y >= self.inbox_top() && y + self.inbox_at.scroll < self.inbox_rows.height {
                    // A shift-click selects from the cursor to here, like visual mode. A press inside the selection
                    // keeps it, to drag it: letting go without dragging selects just that row.
                    let inside = self.inbox_at.anchor.is_some() && self.inbox_at.range().contains(&row) && !e.shift_key();
                    if !inside {
                        self.inbox_at.anchor = if e.shift_key() { self.inbox_at.anchor.or(Some(self.inbox_at.row)) } else { None };
                        self.move_inbox(row);
                    }
                    // Every click on a heading's arrow folds it, however fast they come. Anything else opens
                    // on a double click.
                    if matches!(self.inbox_rows.rows[row], InboxRow::Group(_)) && (self.mouse(e).0) < render::ARROW_W {
                        self.fold_inbox(Action::Fold);
                        self.pressed = None;
                    } else {
                        self.opening = self.doubled(e, (false, row));
                    }
                    self.drag = (!e.shift_key()).then_some(row);
                    self.drag_y = Some((y, y));
                } else {
                    self.hide_cursor();
                }
            }
            // A press on the line beside the file tree takes hold of it, to drag the tree wider or narrower.
            Screen::Pr(_) if self.on_tree_edge(self.mouse(e).0) => self.resizing = true,
            Screen::Pr(key) => {
                // A click in the tree puts the tree's cursor there. On a file it shows the file beside it, as
                // moving onto it does; on a folder it folds.
                if let Some(i) = self.tree_hit(&key, self.mouse(e).0, y) {
                    self.no_cursor = false;
                    self.focus_tree(true);
                    // A shift-click selects from the tree's cursor to here.
                    let tree = &mut self.pr_views.get_mut(&key).unwrap().tree;
                    tree.anchor = if e.shift_key() { tree.anchor.or(Some(tree.row)) } else { None };
                    tree.row = i;
                    match self.tree_nodes(&key).get(i) {
                        // A double click goes to the file's diff, as Enter does.
                        Some(tree::Node::File { file, .. }) => {
                            self.show_file(&key, *file, false);
                            self.opening = self.doubled(e, (true, i));
                        }
                        _ => self.run_tree(&key, Action::Open, None),
                    }
                    self.sync_tree();
                    return self.draw();
                }
                // A click outside the tree gives the keyboard back to the diff.
                self.focus_tree(false);
                let Some(hit) = self.pr_hit(&key, self.mouse(e).0, y) else {
                    self.hide_cursor();
                    return self.draw();
                };
                // What one click acts on does so on every click, however fast they come. The rest is selected,
                // and a double click does what Enter does there.
                match hit {
                    Hit::Fold(i) => {
                        self.select(&key, i, false);
                        self.opening = self.doubled(e, (false, i));
                    }
                    Hit::Arrow(i) => {
                        self.select(&key, i, false);
                        self.fold(&key, Action::Fold);
                    }
                    Hit::Expand(i) => {
                        self.select(&key, i, false);
                        self.run(Action::Open, None);
                    }
                    Hit::Details(i) => {
                        self.select(&key, i, false);
                        self.toggle_details(&key, i);
                    }
                    Hit::Link(i, url) => {
                        self.select(&key, i, false);
                        self.follow(&url);
                    }
                    Hit::Image(i) => {
                        self.select(&key, i, false);
                        self.zoom_in(&key, i);
                    }
                    Hit::Row(i) => {
                        self.select(&key, i, e.shift_key());
                        self.drag = Some(i);
                        self.opening = self.doubled(e, (false, i));
                    }
                }
            }
        }
        self.draw();
    }

    /// Drags select rows; things that do something when clicked show a pointer.
    /// Which row of the file tree the mouse at (`x`, `y`) is over.
    fn tree_hit(&self, key: &str, x: f64, y: f64) -> Option<usize> {
        let view = self.pr_views.get(key)?;
        if x >= self.tree_w() || y < render::TREE_TOP {
            return None;
        }
        let i = ((y - render::TREE_TOP + view.tree.scroll) / render::TREE_ROW_H) as usize;
        (i < self.tree_nodes(key).len()).then_some(i)
    }

    fn mouse_move(&mut self, e: &MouseEvent) {
        // The row under the mouse is live: its long text goes round.
        let on = self.spot_under(self.mouse(e).0, self.mouse(e).1);
        if on != self.mouse_on {
            self.mouse_on = on;
            self.draw();
        }
        let Screen::Pr(key) = self.screen.clone() else {
            let (x, y) = self.mouse(e);
            // A tab the mouse picked up follows it along the strip.
            if e.buttons() & 1 != 0 && self.strip.drag_to(x) {
                self.set_hint("", None);
                return self.draw();
            }
            // What one click acts on is washed over: a tab, the button that adds a section, and the arrows.
            let (on, changed) = self.strip.point((self.tabs && self.drag.is_none()).then_some((x, y)));
            if changed {
                self.draw();
            }
            if let Some(on) = on {
                let _ = self.canvas.style().set_property("cursor", if self.strip.hover.is_some() { "pointer" } else { "default" });
                return match on {
                    Strip::Plus => self.set_hint("Add a section", Some(Action::Section)),
                    Strip::Filter => self.set_hint("Double-click to edit the search", Some(Action::EditSection)),
                    Strip::Back | Strip::Forward => self.set_hint("More sections", None),
                    Strip::Tab(_) | Strip::Gap => self.set_hint("", None),
                };
            }
            let y = self.mouse(e).1 + self.inbox_at.scroll;
            let to = self.inbox_rows.first_below(y);
            // The PR under the mouse is fetched ahead of a click.
            if let Some(key) = self.notification_at(to).and_then(|n| n.key()) {
                self.ensure_pr(&key);
            }
            if e.buttons() & 1 == 0 {
                let on_heading = y >= self.inbox_top() && matches!(self.inbox_rows.rows.get(to), Some(InboxRow::Group(_)));
                let arrow = (on_heading && (self.mouse(e).0) < render::ARROW_W).then_some(to);
                let _ = self.canvas.style().set_property("cursor", if arrow.is_some() { "pointer" } else { "default" });
                match (arrow, on_heading) {
                    (Some(_), _) => self.set_hint("Fold or unfold", Some(Action::Fold)),
                    (None, true) => self.set_hint("Double-click to fold or unfold", Some(Action::Fold)),
                    (None, false) => self.set_hint("", None),
                }
                if arrow != self.hover_arrow {
                    self.hover_arrow = arrow;
                    self.draw();
                }
                return;
            }
            // A dragged PR or folder follows the mouse, and a line shows where it would land.
            let y = self.mouse(e).1;
            if let Some((_, now)) = &mut self.drag_y {
                *now = y;
            }
            let Some((from, _)) = self.dragging() else { return };
            self.drag_x = self.mouse(e).0;
            self.drag_since.get_or_insert_with(js_sys::Date::now);
            self.set_hint("", None);
            self.drop = Some(to).filter(|&to| to != from && self.can_drop(from, to)).map(|to| (to, y < self.inbox_rows.tops[to] + self.inbox_rows.h(to) / 2.0));
            // Over the strip, it can go first in its own section, on that section's tab, and nowhere else.
            self.drop_tab = match self.strip.bar.at(self.drag_x, y) {
                Some(Strip::Tab(tab)) if self.tabs => Some(tab),
                _ => None,
            };
            if self.tabs && y < view::TABS_H {
                self.drop = None;
            }
            let refused = self.drop_tab.is_some_and(|tab| tab != self.inbox_tab);
            let _ = self.canvas.style().set_property("cursor", if refused { "not-allowed" } else { "default" });
            return self.draw();
        };
        // The line beside the file tree drags it wider or narrower.
        if self.resizing {
            // What was at the top of the page stays there, though text beside a wider tree wraps into more lines:
            // the row at the top, or the comment it's in, keeps as much of itself above the top as before.
            let scroll = self.pr_views.get(&key).map_or(0.0, |view| view.at.scroll);
            let whole = |rows: &Rows<Row>, row: Row| {
                let first = rows.rows.iter().position(|&r| r == row)?;
                let span = view::box_rows(&rows.rows, first);
                Some((rows.tops[*span.start()], rows.tops[*span.end()] + rows.h(*span.end()) - rows.tops[*span.start()]))
            };
            let at_top = self.pr_rows.first_below(scroll);
            let top = self.pr_rows.rows.get(at_top).map(|_| self.pr_rows.rows[*view::box_rows(&self.pr_rows.rows, at_top).start()]);
            let held = top.and_then(|row| Some((row, whole(&self.pr_rows, row)?))).map(|(row, (at, h))| (row, (scroll - at) / h.max(1.0)));
            self.tree_width = self.mouse(e).0.max(render::TREE_MIN_W);
            self.relayout();
            if let Some((at, h)) = held.and_then(|(row, _)| whole(&self.pr_rows, row)) {
                let to = (at + held.map_or(0.0, |(_, part)| part) * h).clamp(0.0, (self.pr_rows.height - self.size.1 + STATUS_H).max(0.0));
                self.pr_views.entry(key.clone()).or_default().at.scroll = to;
                self.pr_anim.scroll = to;
                self.snap = true;
            }
            return self.draw();
        }
        if self.on_tree_edge(self.mouse(e).0) && self.drag.is_none() {
            let _ = self.canvas.style().set_property("cursor", "col-resize");
            return self.set_hint("Drag to resize the file tree", None);
        }
        let hit = self.pr_hit(&key, self.mouse(e).0, self.mouse(e).1);
        let on_dir = |i: &usize| matches!(self.tree_nodes(&key).get(*i), Some(tree::Node::Dir { .. }));
        let on_tree = self.tree_hit(&key, self.mouse(e).0, self.mouse(e).1).filter(on_dir).is_some();
        let pointer = on_tree || matches!(hit, Some(Hit::Arrow(_) | Hit::Expand(_) | Hit::Details(_) | Hit::Link(..) | Hit::Image(_)));
        let _ = self.canvas.style().set_property("cursor", if pointer { "pointer" } else { "default" });
        match hit {
            Some(Hit::Fold(_)) => self.set_hint("Double-click to fold or unfold", Some(Action::Fold)),
            Some(Hit::Arrow(_)) => self.set_hint("Fold or unfold", Some(Action::Fold)),
            Some(Hit::Expand(_)) => self.set_hint("Show more of the file", Some(Action::Open)),
            _ => self.set_hint("", None),
        }
        let arrow = match hit {
            Some(Hit::Arrow(i)) => Some(i),
            _ => None,
        };
        // What a click would act on is washed over. What it would only select isn't.
        let x = self.mouse(e).0 - self.tree_w();
        let text_x = render::code_x(self.char_w) + view::BOX_PAD;
        // A line of a comment starts under its box's padding when it's the box's first, and is as tall as
        // its text.
        let in_box = |i: usize, line: &markdown::Line, x: f64, w: f64| {
            let first = *view::box_rows(&self.pr_rows.rows, i).start() == i;
            let h = line.image.as_ref().map_or(LINE_H * line.scale, |image| image.h);
            (i, [text_x + x, if first { render::BOX_TEXT_Y } else { 0.0 } + line.pad.0, w, h])
        };
        let hover = match &hit {
            Some(Hit::Expand(i)) => Some((*i, [0.0, 0.0, self.pr_w(), self.pr_rows.h(*i)])),
            Some(Hit::Details(i)) => self.box_line(&key, *i).and_then(|line| Some(in_box(*i, &line, line.spans.first()?.x, line.spans.iter().map(|s| s.w).sum()))),
            Some(Hit::Link(i, _)) => self.box_line(&key, *i).and_then(|line| {
                let span = line.spans.iter().find(|s| s.url.is_some() && text_x + s.x <= x && x < text_x + s.x + s.w)?;
                Some(in_box(*i, &line, span.x, span.w))
            }),
            Some(Hit::Image(i)) => self.box_line(&key, *i).and_then(|line| Some(in_box(*i, &line, line.image.as_ref()?.x, line.image.as_ref()?.w))),
            _ => None,
        };
        // A link to a PR is fetched while the mouse is on it, to open at once.
        if let Some(Hit::Link(_, url)) = &hit {
            if let Some(linked) = model::parse_pr(url).filter(|_| url.contains("github.com/")) {
                self.ensure_pr(&linked);
            }
        }
        let on_dir = |i: &usize| matches!(self.tree_nodes(&key).get(*i), Some(tree::Node::Dir { .. }));
        let hover_tree = self.tree_hit(&key, self.mouse(e).0, self.mouse(e).1).filter(on_dir);
        if (arrow, hover, hover_tree) != (self.hover_arrow, self.hover, self.hover_tree) {
            (self.hover_arrow, self.hover, self.hover_tree) = (arrow, hover, hover_tree);
            self.draw();
        }
        let (Some(start), Some(Hit::Row(i))) = (self.drag, hit) else { return };
        let Some(view) = self.pr_views.get_mut(&key) else { return };
        if e.buttons() & 1 == 0 || (view.at.row == i && view.at.anchor.is_some()) || (i == start && view.at.anchor.is_none()) {
            return;
        }
        view.at.anchor = Some(start);
        view.at.row = i;
        self.draw();
    }

    /// Double-clicking a diff line starts a comment on it; on a draft or your review, it edits them.
    fn wheel(&mut self, e: &WheelEvent) {
        e.prevent_default();
        if self.zoom.is_some() {
            return;
        }
        // Over the strip, the wheel scrolls the tabs, whichever way it turns.
        if self.screen == Screen::Inbox && self.tabs && self.mouse(e).1 < view::TABS_H {
            self.strip.scroll_to(self.strip.bar.scroll + e.delta_x() + e.delta_y());
            return self.draw();
        }
        if let Screen::Pr(key) = self.screen.clone() {
            // Where the mouse is across the page, since the wheel also turns over the editor.
            if e.client_x() as f64 / self.scale < self.tree_w() {
                let rows = self.tree_nodes(&key).len() as f64 * render::TREE_ROW_H;
                let view_h = self.size.1 - STATUS_H - render::TREE_TOP;
                let tree = &mut self.pr_views.get_mut(&key).unwrap().tree;
                tree.scroll = (tree.scroll + e.delta_y()).clamp(0.0, (rows - view_h).max(0.0));
                return self.draw();
            }
        }
        let (at, height) = match &self.screen {
            Screen::Inbox => (&mut self.inbox_at, self.inbox_rows.height),
            Screen::Pr(key) => (&mut self.pr_views.entry(key.clone()).or_default().at, self.pr_rows.height),
        };
        at.scroll = (at.scroll + e.delta_y()).clamp(0.0, (height - self.size.1 + STATUS_H).max(0.0));
        // The wheel already scrolls smoothly, so what's drawn follows it exactly.
        let scroll = at.scroll;
        match &self.screen {
            Screen::Inbox => self.inbox_anim.scroll = scroll,
            Screen::Pr(_) => self.pr_anim.scroll = scroll,
        }
        self.draw();
    }

    /// Where the mouse is on the canvas, in the units things are laid out in.
    fn mouse(&self, e: &MouseEvent) -> (f64, f64) {
        (e.offset_x() as f64 / self.scale, e.offset_y() as f64 / self.scale)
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
        self.layout_inbox();
        self.strip.reveal(self.inbox_tab);
        self.relayout();
    }

    /// Zooms row `i`'s image in to fill the screen, once it has loaded.
    fn zoom_in(&mut self, key: &str, i: usize) {
        let Some(image) = self.box_line(key, i).and_then(|l| l.image) else { return };
        let Some(size) = self.images.get(&image.url).and_then(render::natural) else { return };
        let (w, h) = render::contain(size, (image.w, image.h));
        let x = self.tree_w() + render::code_x(self.char_w) + view::BOX_PAD + image.x;
        let from = (x, self.pr_rows.tops[i] - self.pr_anim.scroll, w, h);
        self.zoom = Some(Zoom { url: image.url, from, started: js_sys::Date::now(), closing: false, t: 0.0 });
    }

    /// Starts zooming the image back to its place, from as far in as it got.
    fn zoom_out(&mut self) {
        if let Some(zoom) = self.zoom.as_mut().filter(|z| !z.closing) {
            zoom.closing = true;
            zoom.started = js_sys::Date::now() - (1.0 - zoom.t) * anim::ZOOM_MS;
        }
    }

    /// Moves the zoom on to `now`, closing it once it's back. Returns whether it's still moving.
    fn step_zoom(&mut self, now: f64) -> bool {
        let Some(zoom) = &mut self.zoom else { return false };
        let done = ((now - zoom.started) / anim::ZOOM_MS).min(1.0);
        zoom.t = if zoom.closing { 1.0 - done } else { done };
        if zoom.closing && done == 1.0 {
            self.zoom = None;
        }
        done < 1.0
    }

    /// Draws on the next animation frame.
    fn draw(&mut self) {
        if !self.ticking {
            self.ticking = web_sys::window().unwrap().request_animation_frame(&self.tick).is_ok();
        }
    }

    /// The inbox's strip of tabs, to draw, when its sections are tabs.
    fn tabs_scene(&self) -> Option<modeline::tabs::Scene<'_>> {
        let search = self.top_heading().map_or("", |g| &self.inbox_titles[g].source);
        let drop = self.drop_tab.filter(|&tab| tab == self.inbox_tab && self.dragging().is_some());
        self.tabs.then_some(modeline::tabs::Scene { labels: &self.tab_labels, tabs: &self.strip, current: self.inbox_tab, cursor: false, filter: search, pieces: |search| view::qualifier_pieces(search), drop, live: &self.tab_live })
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
        // The editor's textarea sits over the layout, so nothing moves under it while composing.
        let snap = std::mem::take(&mut self.snap) || self.composing.is_some();
        let dt = if snap { f64::INFINITY } else { self.last_frame.map_or(16.0, |last| now - last) };
        let at = self.at();
        let moving = match &self.screen {
            Screen::Inbox => self.inbox_anim.step(&self.inbox_rows, at.scroll, dt),
            Screen::Pr(_) => self.pr_anim.step(&self.pr_rows, at.scroll, dt),
        };
        let zooming = self.step_zoom(now);
        // A page that's loading keeps its bars moving.
        let shrinking = self.drag_since.is_some_and(|since| now - since < SHRINK_MS);
        // A tab held near an end of the tabs scrolls them that way.
        let pull = self.strip.pull();
        self.keep_live(now);
        self.paint();
        // Text that's going round a live row keeps the page drawing.
        let moving = moving || zooming || shrinking || pull || modeline::draw::take_looped() || self.waiting();
        self.last_frame = moving.then_some(now);
        if moving {
            self.draw();
        }
    }

    /// Whether the screen has nothing to show until GitHub answers: a PR that hasn't loaded, or an inbox
    /// loading for the first time.
    fn waiting(&self) -> bool {
        match &self.screen {
            Screen::Inbox => self.inbox.notifications.is_empty() && self.loading.contains("inbox"),
            Screen::Pr(key) => !self.prs.contains_key(key) && self.loading.contains(key),
        }
    }

    fn paint(&self) {
        // While typing a search, highlight what it would find.
        let query = if self.cmd.searching() { Some(self.cmd.value()) } else { self.search.clone().filter(|_| self.highlight) };
        let frame = Frame { theme: &self.theme, size: self.size, dpr: self.dpr * self.scale, char_w: self.char_w, query: query.as_deref().filter(|q| !q.is_empty()), left: 0.0 };
        let at = self.at();
        let visual = at.anchor.map(|_| match &self.screen {
            // In a PR a selection takes in the whole of the units it starts and ends in.
            Screen::Pr(_) if *at.range().end() < self.pr_rows.rows.len() => *self.pr_rows.unit(*at.range().start()).start()..=*self.pr_rows.unit(*at.range().end()).end(),
            _ => at.range(),
        });
        let mut empty = None;
        // The plan's buttons show while it waits for an answer: to write it, or once it's done, to close it.
        let answerable = self.plan.as_ref().filter(|plan| !plan.started || plan.finished()).map(|plan| (plan.ops.len(), plan.started));
        self.header.place_plan_buttons(answerable, self.size, HEADER_H);
        self.fill_header();
        match &self.screen {
            Screen::Inbox if self.waiting() => {
                // As tabs, the sections' titles are on the strip, over bars for the showing one's rows.
                let titles: Vec<&str> = if self.tabs { vec![""] } else { self.sections.iter().map(|s| s.title.as_str()).collect() };
                render::draw_inbox_skeleton(&self.ctx, &frame, &titles, js_sys::Date::now());
                if let Some(tabs) = self.tabs_scene() {
                    modeline::tabs::draw_tabs(&self.ctx, &frame, &tabs);
                }
            }
            Screen::Inbox => {
                let scene = self.inbox_scene();
                render::draw_inbox(&self.ctx, &frame, &scene);
                if self.token.is_none() {
                    empty = Some("No GitHub token yet. Type :token followed by one.\nUse a classic token with the repo and notifications scopes, or the output of `gh auth token`\nafter `gh auth refresh -s notifications`.");
                } else if self.inbox.notifications.is_empty() && !self.loading.contains("inbox") {
                    empty = Some("Inbox zero.");
                }
            }
            Screen::Pr(key) => match self.prs.get(key) {
                Some(pr) => {
                    let view = &self.pr_views[key];
                    let measure = |style, scale, c| self.measurer.measure(style, scale, c);
                    let reviewers = self.reviewers(key);
                    let dealt = self.dealt_rows(key);
                    let resolving: Vec<usize> = (0..pr.threads.len()).filter(|&t| self.edits.resolves.contains_key(&pr.threads[t].node)).collect();
                    let scene = render::PrScene {
                        pr,
                        live: self.live_rows(|spot| match spot {
                            LiveRow::Pr(row) => Some(*row),
                            _ => None,
                        }),
                        hover_arrow: self.hover_arrow,
                        hover: self.hover,
                        rows: &self.pr_anim.rows,
                        fade: &self.pr_anim.fade,
                        focused: !self.tree_focus,
                        cursor: (self.composing.is_none() && !self.no_cursor).then_some(at.row),
                        visual: visual.clone(),
                        scroll: self.pr_anim.scroll,
                        review: self.edits.reviews.get(key),
                        transition: self.edits.transitions.get(key).copied(),
                        rewritten: self.edits.rewritten(key),
                        folds: &view.folds,
                        editing: self.composing.as_ref().map(|c| c.draft.as_ref()),
                        inline: self.composing.as_ref().and_then(|c| c.inline.as_ref()).filter(|i| !i.new).map(|i| (i.first, i.lines.0, i.lines.1)),
                        below: self.composing.as_ref().and_then(|c| c.inline.as_ref()).filter(|i| i.new).map(|i| (i.first, i.lines.0, self.editor_lines as f64 * LINE_H)),
                        owned_only: self.owned_only,
                        images: &self.images,
                        measure: &measure,
                        reviewers: &reviewers,
                        subscribing: self.edits.subscribe.get(key).copied(),
                        resolving: &resolving,
                        dealt: &dealt,
                        since: view.since.as_deref(),
                        me: &self.inbox.me.login,
                    };
                    let (tree_w, w) = (self.tree_w(), self.pr_w());
                    render::draw_pr(&self.ctx, &Frame { size: (w, self.size.1), left: tree_w, ..frame }, &scene);
                    if tree_w > 0.0 {
                        let nodes = self.tree_nodes(key);
                        let tree = render::TreeScene {
                            w: tree_w,
                            nodes: &nodes,
                            live: self.live_rows(|spot| match spot {
                                LiveRow::Tree(node) => Some(*node),
                                _ => None,
                            }),
                            files: &pr.files,
                            current: self.current_file(),
                            cursor: (self.tree_focus && !self.no_cursor).then_some(view.tree.row),
                            selected: view.tree.anchor.filter(|_| self.tree_focus).map(|anchor| anchor.min(view.tree.row)..=anchor.max(view.tree.row)),
                            hover: self.hover_tree,
                            collapsed: &view.tree.collapsed,
                            scroll: view.tree.scroll,
                            count: pr.files.iter().filter(|f| f.mine || !self.owned_only).count(),
                            dealt: &dealt,
                        };
                        render::draw_tree(&self.ctx, &frame, &tree);
                    }
                }
                None if self.waiting() => {
                    let (tree_w, now) = (self.tree_w(), js_sys::Date::now());
                    let title = self.inbox.notification_for(key).map(|n| n.title.as_str());
                    render::draw_pr_skeleton(&self.ctx, &Frame { size: (self.pr_w(), self.size.1), left: tree_w, ..frame }, title, now);
                    if tree_w > 0.0 {
                        render::draw_tree_skeleton(&self.ctx, &frame, tree_w, now);
                    }
                }
                None => render::blank(&self.ctx, &frame),
            },
        }
        let mut status = format!(
            "{}{}",
            if self.mode() == Mode::Visual && !self.standard { "-- VISUAL --  " } else { "" },
            self.typed.shown(),
        );
        if !self.message.is_empty() {
            if !status.is_empty() {
                status += "  ";
            }
            status += &self.message;
        }
        let plan = self.plan.as_ref().map(|p| (p.ops.as_slice(), p.cursor));
        let overlay = render::Overlay { plan, status: &status, empty };
        render::draw_overlay(&self.ctx, &frame, &overlay);
        if let Some((zoom, img)) = self.zoom.as_ref().and_then(|z| Some((z, self.images.get(&z.url)?))) {
            render::draw_zoom(&self.ctx, &frame, img, zoom.from, zoom.t);
        }
        self.position_editor();
    }
}

/// Where to load a picture from. A demo draws its made-up people's pictures, so none is fetched.
fn picture(url: &str) -> String {
    if demo() { demo::picture(url) } else { url.to_string() }
}

/// Fetches the inbox's rows: who you are, your notifications, and what the searches find.
/// `searches` are the search sections' GitHub searches, with each section's index.
async fn list_inbox(token: &str, searches: &[(usize, String)]) -> Result<(Me, Vec<model::Notification>), String> {
    let user = api::call(token, "GET", &format!("{API}/user"), None);
    let teams = api::call(token, "GET", &format!("{API}/user/teams?per_page=100"), None);
    // Every section's search in one query.
    let searched: Vec<(usize, &str)> = searches.iter().map(|(i, q)| (*i, q.as_str())).collect();
    let search_body = serde_json::json!({ "query": github::search_query(&searched) }).to_string();
    let search = (!searches.is_empty()).then(|| api::call(token, "POST", &format!("{API}/graphql"), Some(&search_body)));
    // Unread only: with all=true the API also lists notifications you've marked done, and can't tell them apart.
    let pages = api::pages(token, &format!("{API}/notifications?per_page=50"), 50, 4, api::JSON).await?;
    let login = github::login(&user.await?)?;
    let teams = teams.await.map(|t| github::teams(&t)).unwrap_or_default();
    let mut notifications = Vec::new();
    for page in &pages {
        notifications.extend(github::notifications(page)?);
    }
    if let Some(search) = search {
        let sections: Vec<usize> = searches.iter().map(|(i, _)| *i).collect();
        notifications.extend(github::found(&search.await?, &sections)?);
    }
    Ok((Me { login, teams }, notifications))
}

/// Makes the call `op` says. Returns the call as it was made: a merge says which way it went.
async fn execute(token: &str, op: &Op) -> Result<Op, String> {
    if let Op::Transition { key, to: Transition::Merge } = op {
        let graphql = format!("{API}/graphql");
        let lookup = api::call(token, "POST", &graphql, Some(&github::change_lookup(key))).await?;
        let mut failed = String::new();
        for way in github::merge_ways(&lookup) {
            let answer = api::call(token, "POST", &graphql, Some(&github::change_body(&lookup, way)?)).await?;
            match github::changed(&answer) {
                Ok(()) => return Ok(Op::Transition { key: key.clone(), to: way }),
                Err(e) => failed = e,
            }
        }
        return Err(failed);
    }
    let made = match op {
        Op::Done { id } => api::call(token, "DELETE", &format!("{API}/notifications/threads/{id}"), None).await.map(drop),
        Op::Subscribe { node, to, .. } => {
            let body = github::subscribe_body(node, *to);
            let answer = api::call(token, "POST", &format!("{API}/graphql"), Some(&body)).await?;
            github::subscribed(&answer, *to)
        }
        Op::Transition { key, to } => {
            let graphql = format!("{API}/graphql");
            let lookup = api::call(token, "POST", &graphql, Some(&github::change_lookup(key))).await?;
            let answer = api::call(token, "POST", &graphql, Some(&github::change_body(&lookup, *to)?)).await?;
            github::changed(&answer)
        }
        Op::Resolve { node, to, .. } => {
            let answer = api::call(token, "POST", &format!("{API}/graphql"), Some(&github::resolve_body(node, *to))).await?;
            github::changed(&answer)
        }
        Op::Rewrite { path, body, .. } => {
            // A change of title goes where the description does, as the title. A reply is new; a review's
            // message is replaced; everything else is patched.
            let (method, path, field) = match path.strip_suffix("#title") {
                Some(pr) => ("PATCH", pr, "title"),
                None if path.ends_with("/replies") => ("POST", path.as_str(), "body"),
                None if path.contains("/reviews/") => ("PUT", path.as_str(), "body"),
                None => ("PATCH", path.as_str(), "body"),
            };
            api::call(token, method, &format!("{API}/{path}"), Some(&serde_json::json!({ field: body }).to_string())).await.map(drop)
        }
        Op::Request { key, requests } => {
            let (repo, number) = key.split_once('#').ok_or("bad PR key")?;
            let url = format!("{API}/repos/{repo}/pulls/{number}/requested_reviewers");
            if !requests.add.is_empty() {
                api::call(token, "POST", &url, Some(&github::reviewers_body(&requests.add))).await?;
            }
            if !requests.remove.is_empty() {
                api::call(token, "DELETE", &url, Some(&github::reviewers_body(&requests.remove))).await?;
            }
            Ok(())
        }
        Op::Submit { key, review } => {
            let (repo, number) = key.split_once('#').ok_or("bad PR key")?;
            let url = format!("{API}/repos/{repo}/pulls/{number}/reviews");
            api::call(token, "POST", &url, Some(&github::review_body(review))).await.map(drop)
        }
    };
    made.map(|()| op.clone())
}
