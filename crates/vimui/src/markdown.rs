//! Markdown to lines of styled text, each span placed at an x on its line. Prose is in a proportional font and
//! code in monospace, so widths come from a `Measure`: given the same one, a body's layout depends only on its
//! text and width.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::syntax::{self, Token};
use crate::rows::LINE_H;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Style {
    Plain,
    Bold,
    Italic,
    Code,
    /// Code in a block whose language we know, coloured by token.
    Syntax(Token),
    Link,
    /// Quotes, struck-through text and list markers.
    Muted,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub style: Style,
    /// Where a link goes.
    pub url: Option<String>,
    /// Where it starts on its line, and how wide it is, in pixels.
    pub x: f64,
    pub w: f64,
}

/// A table's borders on a line: vertical lines at each of `xs` through the whole line, and lines along its top
/// and bottom.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edges {
    pub xs: Vec<f64>,
    pub top: bool,
    pub bottom: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub spans: Vec<Span>,
    /// Text size relative to body text: bigger for headings.
    pub scale: f64,
    /// Space above and below the text, which table cells have.
    pub pad: (f64, f64),
    pub edges: Option<Edges>,
    /// A horizontal rule through the middle, for `---`.
    pub rule: bool,
    /// A picture filling the line.
    pub image: Option<Image>,
    /// Which of its text's <details> this is the summary of, counting from the first.
    pub details: Option<usize>,
    /// The lines of the text it was written on, first and last, counting from 0: one line, or all of a
    /// table or a code block, which read as one piece. None for the blank lines between blocks.
    pub src: Option<(usize, usize)>,
}

/// A picture, and the box it's drawn to fit inside.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub url: String,
    pub x: f64,
    pub w: f64,
    pub h: f64,
}

impl Line {
    pub fn new(spans: Vec<Span>, scale: f64) -> Line {
        Line { spans, scale, pad: (0.0, 0.0), edges: None, rule: false, image: None, details: None, src: None }
    }

    /// In whole pixels, so the rows a box is cut into meet without seams.
    pub fn height(&self) -> f64 {
        if let Some(image) = &self.image {
            return image.h.round() + IMAGE_PAD;
        }
        (LINE_H * self.scale).round() + self.pad.0 + self.pad.1
    }
}

/// How wide a character is in a style, at a scale of body text's size.
pub type Measure<'a> = &'a dyn Fn(Style, f64, char) -> f64;

/// How much bigger each heading level is than body text. Even an H1 stays smaller than the PR's title.
fn heading_scale(level: HeadingLevel) -> f64 {
    match level {
        HeadingLevel::H1 => 1.4,
        HeadingLevel::H2 => 1.2,
        HeadingLevel::H3 => 1.1,
        _ => 1.0,
    }
}

/// How far each quote and each nested list moves text right.
const QUOTE_W: f64 = 14.0;
const INDENT_W: f64 = 18.0;
/// Space either side of a table cell's text.
const CELL_PAD: f64 = 8.0;
/// The narrowest a table column gets when the table doesn't fit.
const MIN_COLUMN: f64 = 48.0;
/// The tallest an image gets, and how tall one is when its size isn't given.
const MAX_IMAGE_H: f64 = 400.0;
const UNSIZED_IMAGE_H: f64 = 240.0;
/// Space under an image.
const IMAGE_PAD: f64 = 6.0;

/// A character, its style, and its link: 0 for none, else 1 + an index into `Out::urls`.
type Run = (char, Style, usize);

/// What goes before a block's text: quote bars, then a list marker on its first line. `x` is where the marker
/// starts; text starts after it, on every line.
struct Lead {
    bars: usize,
    marker: String,
    x: f64,
}

thread_local! {
    /// How big each picture that has loaded is, by its URL: a picture that doesn't say its size gets this one.
    static SIZES: std::cell::RefCell<std::collections::HashMap<String, (f64, f64)>> = Default::default();
}

/// Notes that the picture at `url` is `size` pixels. Returns whether that's news.
pub fn know_size(url: &str, size: (f64, f64)) -> bool {
    SIZES.with_borrow_mut(|sizes| sizes.insert(url.to_string(), size) != Some(size))
}

/// Renders `text` into lines at most `width` pixels wide. HTML is left out, except for `<img>`, and each
/// `<details>`, which shows as its summary, with its content below only when `open` says so for it: the
/// first is 0. Images get lines of their own.
pub fn lines(text: &str, width: f64, open: &dyn Fn(usize) -> bool, measure: Measure) -> Vec<Line> {
    let mut out = Out { lines: Vec::new(), gap: false, urls: Vec::new(), scale: 1.0, measure, src: None };
    // Where each line of `text` starts, to tell which line something was written on.
    let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect();
    let line_of = |at: usize| starts.partition_point(|&start| start <= at).saturating_sub(1);
    // The table or code block being read, as its first and last lines.
    let mut block: Option<(usize, usize)> = None;
    let mut runs: Vec<Run> = Vec::new();
    // Each table row's cells, until the table ends and column widths are known.
    let mut table: Option<Vec<Vec<Vec<Run>>>> = None;
    let (mut bold, mut italic, mut link, mut muted, mut code_block) = (0, 0, 0, 0, false);
    // Whether a comment in the HTML is still open from an earlier line of it.
    let mut commenting = false;
    // Inside an HTML `<code>`.
    let mut code = 0;
    // Inside an image, whose alt text isn't shown.
    let mut image = 0;
    // The language a fenced code block names, when we know it.
    let mut code_lang = None;
    let mut quotes = 0;
    // Each open list's next number, or None for bullets.
    let mut lists: Vec<Option<u64>> = Vec::new();
    // The marker waiting for an item's first line.
    let mut marker = String::new();
    // How many <details> we're in, the depth of the closed one hiding everything, and the summary being read.
    let (mut details, mut hidden, mut summary) = (0, None, None::<String>);
    // How many summaries have started, hidden ones too, so each <details> keeps its number as others open.
    let mut summaries = 0;
    // The line each open <details> started on, and for the closed one, which it is.
    let (mut opened, mut closed): (Vec<usize>, Option<usize>) = (Vec::new(), None);

    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES;
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        let written = (line_of(range.start), line_of(range.end.saturating_sub(1).max(range.start)));
        // Text that starts a line of output says where that line was written.
        let starts_line = runs.is_empty() && table.is_none();
        match &event {
            Event::Start(Tag::Table(_) | Tag::CodeBlock(_)) => block = Some(written),
            Event::Text(_) | Event::Code(_) | Event::TaskListMarker(_) if starts_line => out.src = Some(block.unwrap_or((written.0, written.0))),
            Event::Html(_) | Event::InlineHtml(_) | Event::Rule | Event::Start(Tag::Image { .. }) if starts_line => out.src = Some(block.unwrap_or(written)),
            _ => {}
        }
        let style_of = |link: usize, code: bool, bold: i32, italic: i32, muted: usize| match (link, code, bold, italic, muted) {
            (1.., ..) => Style::Link,
            (_, true, ..) => Style::Code,
            (_, _, 1.., _, _) => Style::Bold,
            (_, _, _, 1.., _) => Style::Italic,
            (.., 1..) => Style::Muted,
            _ => Style::Plain,
        };
        let style = style_of(link, code_block || code > 0, bold, italic, muted + quotes);
        let lead = |marker: &mut String| Lead {
            bars: quotes,
            marker: std::mem::take(marker),
            x: quotes as f64 * QUOTE_W + lists.len().saturating_sub(1) as f64 * INDENT_W,
        };
        if let Event::Html(html) | Event::InlineHtml(html) = &event {
            // Like `lead`, without holding on to what the tags below change.
            let lead_at = |quotes: usize, depth: usize, marker: &mut String| Lead {
                bars: quotes,
                marker: std::mem::take(marker),
                x: quotes as f64 * QUOTE_W + depth.saturating_sub(1) as f64 * INDENT_W,
            };
            // A comment can run over several of these, one a line.
            let html = uncommented(html, &mut commenting);
            for part in html_parts(&html) {
                if matches!(part, Html::Open("summary")) {
                    summaries += 1;
                }
                // Ends the line being read, with a blank line after it or not.
                macro_rules! flush {
                    ($gap:expr) => {
                        out.flush(&mut runs, lead_at(quotes, lists.len(), &mut marker), width, $gap)
                    };
                }
                match part {
                    Html::Open("details") => {
                        details += 1;
                        opened.push(written.0);
                    }
                    Html::Close("details") => {
                        flush!(true);
                        opened.pop();
                        if hidden == Some(details) {
                            hidden = None;
                            // A closed <details> is one piece, with all it hides.
                            let summary = out.lines.iter_mut().filter(|line| line.details.is_some() && line.details == closed);
                            summary.for_each(|line| line.src = line.src.map(|(first, _)| (first, written.1)));
                        }
                        details -= 1;
                        // What comes after a <details> starts after a blank line, unless it's another's summary.
                        out.gap = true;
                    }
                    _ if hidden.is_some() => {}
                    Html::Open("summary") => summary = Some(String::new()),
                    Html::Close("summary") => {
                        let Some(text) = summary.take() else { continue };
                        let (nth, open) = (summaries - 1, open(summaries - 1));
                        flush!(true);
                        // Closed summaries stack without gaps between them.
                        if out.lines.last().is_some_and(|line| line.details.is_some()) {
                            out.gap = false;
                        }
                        runs.extend(if open { "▾ " } else { "▸ " }.chars().map(|c| (c, Style::Muted, 0)));
                        runs.extend(unescape(&text).split_whitespace().collect::<Vec<_>>().join(" ").chars().map(|c| (c, Style::Bold, 0)));
                        let before = out.lines.len();
                        flush!(open);
                        // The blank line before a summary isn't part of it.
                        // The summary's piece starts where its <details> does.
                        let start = opened.last().copied();
                        for line in out.lines[before..].iter_mut().filter(|line| !line.spans.is_empty()) {
                            line.details = Some(nth);
                            line.src = line.src.map(|(first, last)| (start.unwrap_or(first).min(first), last));
                        }
                        if !open {
                            hidden = Some(details);
                            closed = Some(nth);
                        }
                    }
                    Html::Text(t) if summary.is_some() => summary.iter_mut().for_each(|s| s.push_str(t)),
                    Html::Img { src, size } => {
                        flush!(false);
                        out.image(src, size, lead_at(quotes, lists.len(), &mut marker).x, width);
                    }
                    // Text in HTML runs its spaces and line breaks together, except inside <pre>.
                    Html::Text(t) => {
                        let style = style_of(link, code_block || code > 0, bold, italic, muted + quotes);
                        for c in unescape(t).chars() {
                            let space = c.is_whitespace() && !code_block;
                            if !space || runs.last().is_some_and(|r| r.0 != ' ' && r.0 != '\n') {
                                runs.push((if space { ' ' } else { c }, style, link_id(link, &out.urls)));
                            }
                        }
                    }
                    Html::Open("p") => flush!(false),
                    Html::Close("p") => flush!(true),
                    Html::Open("br") if !runs.is_empty() => runs.push(('\n', Style::Plain, 0)),
                    Html::Open("hr") => {
                        flush!(false);
                        out.push(Line { rule: true, ..Line::new(Vec::new(), 1.0) }, true);
                    }
                    Html::Open(h @ ("h1" | "h2" | "h3" | "h4")) => {
                        flush!(false);
                        bold += 1;
                        out.scale = heading_scale(match h {
                            "h1" => HeadingLevel::H1,
                            "h2" => HeadingLevel::H2,
                            "h3" => HeadingLevel::H3,
                            _ => HeadingLevel::H4,
                        });
                    }
                    Html::Close("h1" | "h2" | "h3" | "h4") => {
                        flush!(true);
                        bold -= 1;
                        out.scale = 1.0;
                    }
                    Html::Open(list @ ("ul" | "ol")) => {
                        flush!(false);
                        lists.push((list == "ol").then_some(1));
                    }
                    Html::Close("ul" | "ol") => {
                        flush!(false);
                        lists.pop();
                        out.gap = lists.is_empty();
                    }
                    Html::Open("li") => {
                        flush!(false);
                        marker = match lists.last_mut() {
                            Some(Some(n)) => {
                                *n += 1;
                                format!("{}. ", *n - 1)
                            }
                            _ => "• ".into(),
                        };
                    }
                    Html::Close("li") => flush!(false),
                    Html::Open("blockquote") => {
                        flush!(false);
                        quotes += 1;
                    }
                    // A stray closing tag closes nothing.
                    Html::Close("blockquote") => {
                        flush!(true);
                        quotes = quotes.saturating_sub(1);
                    }
                    Html::Open("pre") => {
                        flush!(false);
                        code_block = true;
                    }
                    Html::Close("pre") => {
                        flush!(true);
                        code_block = false;
                    }
                    Html::Open("code") => code += 1,
                    Html::Close("code") => code -= 1,
                    Html::Open("strong") => bold += 1,
                    Html::Close("strong") => bold -= 1,
                    Html::Open("em") => italic += 1,
                    Html::Close("em") => italic -= 1,
                    Html::Open("del") => muted += 1,
                    Html::Close("del") => muted = muted.saturating_sub(1),
                    Html::Link(href) => {
                        link += 1;
                        out.urls.push(unescape(href));
                    }
                    Html::Close("a") => link = link.saturating_sub(1),
                    _ => {}
                }
            }
            continue;
        }
        if hidden.is_some() {
            continue;
        }
        if let Some(s) = &mut summary {
            if let Event::Text(t) | Event::Code(t) = &event {
                s.push_str(t);
            }
            continue;
        }
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                bold += 1;
                out.scale = heading_scale(level);
            }
            Event::End(TagEnd::Heading(_)) => {
                bold -= 1;
                out.flush(&mut runs, lead(&mut marker), width, true);
                out.scale = 1.0;
            }
            Event::Start(Tag::Strong) => bold += 1,
            Event::End(TagEnd::Strong) => bold -= 1,
            Event::Start(Tag::Emphasis) => italic += 1,
            Event::End(TagEnd::Emphasis) => italic -= 1,
            Event::Start(Tag::Link { dest_url, .. }) => {
                link += 1;
                out.urls.push(dest_url.to_string());
            }
            Event::End(TagEnd::Link) => link -= 1,
            Event::Start(Tag::Image { dest_url, .. }) => {
                image += 1;
                out.flush(&mut runs, lead(&mut marker), width, false);
                out.image(&dest_url, None, lead(&mut marker).x, width);
            }
            Event::End(TagEnd::Image) => image -= 1,
            Event::Start(Tag::Strikethrough) => muted += 1,
            Event::End(TagEnd::Strikethrough) => muted -= 1,
            Event::Start(Tag::BlockQuote(_)) => quotes += 1,
            Event::End(TagEnd::BlockQuote(_)) => quotes -= 1,
            Event::Start(Tag::CodeBlock(kind)) => {
                code_block = true;
                code_lang = match kind {
                    CodeBlockKind::Fenced(info) => info.split_whitespace().next().and_then(syntax::named),
                    CodeBlockKind::Indented => None,
                };
            }
            Event::Start(Tag::List(start)) => {
                if !lists.is_empty() {
                    out.flush(&mut runs, lead(&mut marker), width, false);
                }
                lists.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
                out.gap = lists.is_empty();
            }
            Event::Start(Tag::Item) => {
                out.flush(&mut runs, lead(&mut marker), width, false);
                marker = match lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    _ => "• ".into(),
                };
            }
            Event::End(TagEnd::Item) => out.flush(&mut runs, lead(&mut marker), width, false),
            Event::End(TagEnd::Paragraph) => out.flush(&mut runs, lead(&mut marker), width, true),
            Event::End(TagEnd::CodeBlock) => {
                code_block = false;
                // A code block's text ends with its last newline.
                if runs.last().is_some_and(|r| r.0 == '\n') {
                    runs.pop();
                }
                if let Some(lang) = code_lang.take() {
                    let mut state = syntax::State::Code;
                    for line in runs.split_mut(|r| r.0 == '\n') {
                        let text: String = line.iter().map(|r| r.0).collect();
                        for (run, token) in line.iter_mut().zip(syntax::line(lang, &text, &mut state)) {
                            run.1 = Style::Syntax(token);
                        }
                    }
                }
                out.src = block.take().or(out.src);
                out.flush(&mut runs, lead(&mut marker), width, true);
            }
            Event::Start(Tag::Table(_)) => table = Some(Vec::new()),
            Event::Start(Tag::TableHead | Tag::TableRow) => table.iter_mut().for_each(|t| t.push(Vec::new())),
            Event::End(TagEnd::TableCell) => {
                if let Some(row) = table.as_mut().and_then(|t| t.last_mut()) {
                    row.push(std::mem::take(&mut runs));
                }
            }
            Event::End(TagEnd::Table) => {
                let at = lead(&mut marker).x;
                out.src = block.take();
                out.table(table.take().unwrap_or_default(), at, width - at);
            }
            Event::Text(_) | Event::Code(_) if image > 0 => {}
            // A URL written out in plain text is a link to itself. So is a reference to an issue or PR.
            Event::Text(t) if link == 0 && style != Style::Code => {
                let mut rest = &t[..];
                while let Some((before, url)) = bare_link(rest) {
                    runs.extend(before.chars().map(|c| (c, style, 0)));
                    out.urls.push(url.to_string());
                    runs.extend(url.chars().map(|c| (c, Style::Link, out.urls.len())));
                    rest = &rest[before.len() + url.len()..];
                }
                runs.extend(rest.chars().map(|c| (c, style, 0)));
            }
            Event::Text(t) => runs.extend(t.chars().map(|c| (c, style, link_id(link, &out.urls)))),
            Event::Code(t) => runs.extend(t.chars().map(|c| (c, Style::Code, link_id(link, &out.urls)))),
            // GitHub breaks a comment's lines where they were written.
            Event::SoftBreak => runs.push(('\n', style, 0)),
            Event::HardBreak => runs.push(('\n', style, 0)),
            Event::TaskListMarker(done) => runs.extend(if done { "[x] " } else { "[ ] " }.chars().map(|c| (c, Style::Muted, 0))),
            Event::Rule => out.push(Line { rule: true, ..Line::new(Vec::new(), 1.0) }, true),
            _ => {}
        }
    }
    out.flush(&mut runs, Lead { bars: 0, marker: String::new(), x: 0.0 }, width, false);
    cover(&mut out.lines, text);
    out.lines
}

/// Makes every line of `text` part of some unit of `lines`, so all of it can be reached to edit. A written
/// line that shows as nothing joins the unit before it: a closed <details> holds what it hides, and a comment
/// in HTML rides with the line above. Blank lines become the blank line shown between two blocks, when there
/// is one.
fn cover(lines: &mut [Line], text: &str) {
    let written: Vec<&str> = text.split('\n').collect();
    let set = |lines: &mut [Line], unit: std::ops::Range<usize>, src: (usize, usize)| lines[unit].iter_mut().for_each(|line| line.src = Some(src));
    // The first written line no unit holds yet, and the unit before the one being read.
    let (mut next, mut before): (usize, Option<std::ops::Range<usize>>) = (0, None);
    let mut i = 0;
    while i < lines.len() {
        let Some((first, last)) = lines[i].src else {
            i += 1;
            continue;
        };
        let end = (i..lines.len()).find(|&j| lines[j].src != Some((first, last))).unwrap_or(lines.len());
        let mut src = (first, last);
        if first > next {
            // What's between goes to the unit before, up to the first blank line. The blank lines there are
            // the gap's, and anything after them leads into this unit.
            let gap = (i > 0 && lines[i - 1].src.is_none()).then(|| i - 1);
            let blank = gap.and_then(|_| (next..first).find(|&k| written[k].trim().is_empty()));
            let kept = blank.unwrap_or(first);
            let after = blank.map_or(first, |blank| (blank..first).find(|&k| !written[k].trim().is_empty()).unwrap_or(first));
            match (&before, kept > next) {
                (Some(unit), true) => {
                    let (start, _) = lines[unit.start].src.unwrap_or((next, next));
                    set(lines, unit.clone(), (start, kept - 1));
                }
                (None, true) => src = (next, last),
                _ => {}
            }
            if let (Some(gap), Some(blank)) = (gap, blank) {
                lines[gap].src = Some((blank, after - 1));
                src = (after, last);
            }
        }
        set(lines, i..end, src);
        next = next.max(last + 1);
        before = Some(i..end);
        i = end;
    }
    // What's written after the last unit is part of it.
    if let (Some(unit), true) = (before, next < written.len()) {
        if let Some((start, _)) = lines[unit.start].src {
            set(lines, unit, (start, written.len() - 1));
        }
    }
}

/// The first URL written out in `text`, and the text before it. It starts at a word's start, runs to the next
/// space or bracket, and leaves out the punctuation that ends a sentence.
fn bare_url(text: &str) -> Option<(&str, &str)> {
    let starts = text.match_indices("http").map(|(i, _)| i);
    let start = starts.filter(|&i| !text[..i].ends_with(|c: char| c.is_alphanumeric())).find(|&i| {
        let rest = text[i..].strip_prefix("https://").or_else(|| text[i..].strip_prefix("http://"));
        rest.is_some_and(|host| host.starts_with(|c: char| c.is_alphanumeric()))
    })?;
    let end = text[start..].find(|c: char| c.is_whitespace() || "<>\"`".contains(c)).map_or(text.len(), |n| start + n);
    let url = text[start..end].trim_end_matches(|c: char| ".,;:!?'".contains(c));
    // A closing bracket ends the URL unless it closes one inside it.
    let url = if url.ends_with(')') && !url.contains('(') { url.trim_end_matches(')') } else { url };
    Some((&text[..start], url))
}

/// The first reference to an issue or PR written out in `text` the way GitHub links them, `#12` or
/// `owner/repo#12`, and the text before it. The reference is its own link: who follows it knows the repo.
fn reference(text: &str) -> Option<(&str, &str)> {
    let named = |c: char| c.is_ascii_alphanumeric() || "._-/".contains(c);
    text.match_indices('#').find_map(|(hash, _)| {
        let digits = text[hash + 1..].chars().take_while(char::is_ascii_digit).count();
        let end = hash + 1 + digits;
        let repo_len = text[..hash].chars().rev().take_while(|&c| named(c)).count();
        let repo = &text[hash - repo_len..hash];
        // A bare number stands apart from the word before it; a repo is an owner and a name.
        let apart = !text[..hash].ends_with(|c: char| c.is_alphanumeric() || c == '&');
        let whole = repo.split('/').count() == 2 && repo.split('/').all(|part| !part.is_empty());
        let ends = !text[end..].starts_with(|c: char| c.is_alphanumeric() || c == '_');
        (digits > 0 && ends && if repo.is_empty() { apart } else { whole }).then(|| (&text[..hash - repo_len], &text[hash - repo_len..end]))
    })
}

/// The first URL or reference written out in `text`, whichever comes first, and the text before it.
fn bare_link(text: &str) -> Option<(&str, &str)> {
    let found = [bare_url(text), reference(text)];
    found.into_iter().flatten().min_by_key(|(before, _)| before.len())
}

/// The link text is in: the last one opened, if any is open.
fn link_id(open: usize, urls: &[String]) -> usize {
    if open > 0 { urls.len() } else { 0 }
}

enum Html<'a> {
    /// A tag we show something for, by its name, or "" for any other.
    Open(&'static str),
    Close(&'static str),
    Text(&'a str),
    /// An `<a>` and where it goes.
    Link(&'a str),
    /// An image, with its width and height when both are given.
    Img { src: &'a str, size: Option<(f64, f64)> },
}

/// Splits HTML into tags and the text between them.
/// A tag's attribute, written as `name="value"`.
fn attr<'t>(tag: &'t str, name: &str) -> Option<&'t str> {
    let key = format!(" {name}=\"");
    let start = tag.find(&key)? + key.len();
    let len = tag[start..].find('"')?;
    Some(&tag[start..start + len])
}

/// HTML text with its `&amp;`-style entities read: the named ones GitHub writes, and numbered ones.
fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let read = rest[1..].find(';').filter(|len| *len <= 8).and_then(|len| {
            let name = &rest[1..1 + len];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => {
                    let code = name.strip_prefix('#')?;
                    let n = code.strip_prefix(['x', 'X']).map_or_else(|| code.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok())?;
                    char::from_u32(n)
                }
            };
            c.map(|c| (c, len + 2))
        });
        match read {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

/// `html` without its `<!-- comments -->`. `open` says whether one is still open from the HTML before, and is
/// left saying whether one is open at the end.
fn uncommented(html: &str, open: &mut bool) -> String {
    let mut out = String::new();
    let mut rest = html;
    loop {
        match (*open, rest.find(if *open { "-->" } else { "<!--" })) {
            (true, Some(end)) => rest = &rest[end + 3..],
            (true, None) => return out,
            (false, Some(start)) => {
                out.push_str(&rest[..start]);
                rest = &rest[start + 4..];
            }
            (false, None) => return out + rest,
        }
        *open = !*open;
    }
}

fn html_parts(html: &str) -> Vec<Html<'_>> {
    let mut parts = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        parts.push(Html::Text(&rest[..start]));
        let Some(end) = rest[start..].find('>') else { break };
        let tag = &rest[start + 1..start + end];
        let name: String = tag.trim_start_matches('/').chars().take_while(char::is_ascii_alphanumeric).collect();
        let lower = name.to_ascii_lowercase();
        let size = attr(tag, "width").zip(attr(tag, "height")).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
        // The tags that show as something, with each other name for the same thing.
        let known = match lower.as_str() {
            "details" => "details",
            "summary" => "summary",
            "p" | "div" => "p",
            "br" => "br",
            "hr" => "hr",
            "h1" => "h1",
            "h2" => "h2",
            "h3" => "h3",
            "h4" | "h5" | "h6" => "h4",
            "ul" => "ul",
            "ol" => "ol",
            "li" => "li",
            "blockquote" => "blockquote",
            "pre" => "pre",
            "code" | "tt" | "kbd" => "code",
            "strong" | "b" => "strong",
            "em" | "i" => "em",
            "del" | "s" => "del",
            "a" => "a",
            _ => "",
        };
        parts.push(match (lower.as_str(), attr(tag, "src"), attr(tag, "href")) {
            ("img", Some(src), _) => Html::Img { src, size },
            ("a", _, Some(href)) if !tag.starts_with('/') => Html::Link(href),
            _ if tag.starts_with('/') => Html::Close(known),
            _ => Html::Open(known),
        });
        rest = &rest[start + end + 1..];
    }
    parts.push(Html::Text(rest));
    parts
}

const CODE_GAP: f64 = 3.0;

struct Out<'a> {
    lines: Vec<Line>,
    /// Whether the next block starts after a blank line.
    gap: bool,
    /// Every link's URL, in order.
    urls: Vec<String>,
    /// The size of the text being read: bigger in headings.
    scale: f64,
    measure: Measure<'a>,
    /// Where the lines being added were written: see `Line::src`.
    src: Option<(usize, usize)>,
}

impl Out<'_> {
    fn width(&self, runs: &[Run], scale: f64) -> f64 {
        (0..runs.len()).map(|i| code_gap(runs, i) + (self.measure)(runs[i].1, scale, runs[i].0)).sum()
    }

    /// Runs as spans from `x`, one per stretch of the same style and link.
    fn spans(&self, runs: &[Run], mut x: f64, scale: f64) -> Vec<Span> {
        let mut spans: Vec<Span> = Vec::new();
        for (i, &(c, style, link)) in runs.iter().enumerate() {
            let url = link.checked_sub(1).map(|i| self.urls[i].clone());
            let w = (self.measure)(style, scale, c);
            x += code_gap(runs, i);
            match spans.last_mut() {
                Some(span) if span.style == style && span.url == url => {
                    span.text.push(c);
                    span.w += w;
                }
                _ => spans.push(Span { text: c.to_string(), style, url, x, w }),
            }
            x += w;
        }
        spans
    }

    /// Adds a line, after a blank one if the block before asked for a gap.
    fn push(&mut self, line: Line, gap_after: bool) {
        if self.gap && !self.lines.is_empty() {
            self.lines.push(Line::new(Vec::new(), 1.0));
        }
        self.lines.push(Line { src: self.src, ..line });
        self.gap = gap_after;
    }

    /// Adds a line holding an image from `x`: as wide as `size` says, or the room there is, and no taller
    /// than `MAX_IMAGE_H`.
    fn image(&mut self, url: &str, size: Option<(f64, f64)>, x: f64, width: f64) {
        let room = width - x;
        // Its own size if it says one, else the picture's once it has loaded. Never bigger than that.
        let (w, h) = match size.or_else(|| SIZES.with_borrow(|sizes| sizes.get(url).copied())) {
            Some((w, h)) if w > 0.0 && h > 0.0 => {
                let fit = (room / w).min(MAX_IMAGE_H / h).min(1.0);
                (w * fit, h * fit)
            }
            _ => (room, UNSIZED_IMAGE_H),
        };
        let image = Image { url: url.to_string(), x, w, h };
        self.push(Line { image: Some(image), ..Line::new(Vec::new(), 1.0) }, false);
        self.gap = true;
    }

    /// Wraps the pending text into lines after `lead`.
    fn flush(&mut self, runs: &mut Vec<Run>, lead: Lead, width: f64, gap_after: bool) {
        if runs.is_empty() {
            return;
        }
        let muted = |text: &str| text.chars().map(|c| (c, Style::Muted, 0)).collect::<Vec<_>>();
        let text_x = lead.x + self.width(&muted(&lead.marker), self.scale);
        let measure = self.measure;
        // Each piece, with how many line breaks come before it.
        let pieces: Vec<(usize, &[Run])> = runs
            .split(|r| r.0 == '\n')
            .enumerate()
            .flat_map(|(k, line)| wrap(line, (width - text_x).max(60.0), self.scale, measure).into_iter().map(move |piece| (k, piece)))
            .collect();
        // A line written by itself moves down a line at each break; a table or code block stays one piece.
        let src = self.src;
        let lines: Vec<(Option<(usize, usize)>, Line)> = pieces
            .iter()
            .enumerate()
            .map(|(i, (k, piece))| {
                let mut spans: Vec<Span> = (0..lead.bars).flat_map(|k| self.spans(&muted("│"), k as f64 * QUOTE_W, 1.0)).collect();
                if i == 0 {
                    spans.extend(self.spans(&muted(&lead.marker), lead.x, self.scale));
                }
                spans.extend(self.spans(piece, text_x, self.scale));
                let src = src.map(|(first, last)| if first == last { (first + k, first + k) } else { (first, last) });
                (src, Line::new(spans, self.scale))
            })
            .collect();
        for (src, line) in lines {
            self.src = src;
            self.push(line, false);
        }
        runs.clear();
        self.gap = gap_after;
    }

    /// Lays out a table from `x`, its cells' text lined up in columns with borders around them. A table wider
    /// than `room` has its widest columns narrowed and their text wrapped, with borders between every row.
    fn table(&mut self, mut rows: Vec<Vec<Vec<Run>>>, x: f64, room: f64) {
        for run in rows.iter_mut().take(1).flatten().flatten() {
            if run.1 == Style::Plain {
                run.1 = Style::Bold;
            }
        }
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut widths: Vec<f64> =
            (0..columns).map(|c| rows.iter().filter_map(|r| r.get(c)).map(|cell| self.width(cell, 1.0)).fold(0.0, f64::max)).collect();
        let total = |widths: &[f64]| widths.iter().map(|w| w + 2.0 * CELL_PAD).sum::<f64>();
        let narrowed = total(&widths) > room;
        while total(&widths) > room {
            let Some(widest) = (0..columns).filter(|&c| widths[c] > MIN_COLUMN).max_by(|&a, &b| widths[a].total_cmp(&widths[b])) else {
                break;
            };
            widths[widest] = (widths[widest] - 4.0).max(MIN_COLUMN);
        }
        let xs: Vec<f64> = std::iter::once(x)
            .chain(widths.iter().scan(x, |edge, w| {
                *edge += w + 2.0 * CELL_PAD;
                Some(*edge)
            }))
            .collect();
        let count = rows.len();
        for (i, row) in rows.iter().enumerate() {
            let cells: Vec<Vec<&[Run]>> =
                widths.iter().enumerate().map(|(c, &w)| row.get(c).map_or(Vec::new(), |cell| wrap(cell, w, 1.0, self.measure))).collect();
            let height = cells.iter().map(Vec::len).max().unwrap_or(0).max(1);
            for k in 0..height {
                let spans = cells.iter().enumerate().filter_map(|(c, parts)| Some(self.spans(parts.get(k)?, xs[c] + CELL_PAD, 1.0))).flatten().collect();
                let (first, last) = (k == 0, k + 1 == height);
                let edges = Edges { xs: xs.clone(), top: first && i == 0, bottom: last && (i == 0 || i + 1 == count || narrowed) };
                let pad = (if first { 4.0 } else { 0.0 }, if last { 4.0 } else { 0.0 });
                self.push(Line { pad, edges: Some(edges), ..Line::new(spans, 1.0) }, false);
            }
        }
        self.gap = true;
    }
}

/// The room before `runs[i]` when code starts or ends there, so its box doesn't touch the text beside it.
fn code_gap(runs: &[Run], i: usize) -> f64 {
    let code = |run: &Run| matches!(run.1, Style::Code | Style::Syntax(_));
    if i > 0 && code(&runs[i - 1]) != code(&runs[i]) { CODE_GAP } else { 0.0 }
}

/// Splits a line into pieces at most `width` pixels wide, breaking after a space when one is past the middle.
fn wrap<'r>(runs: &'r [Run], width: f64, scale: f64, measure: Measure) -> Vec<&'r [Run]> {
    let mut out = Vec::new();
    let mut rest = runs;
    loop {
        let mut w = 0.0;
        let over = (0..rest.len()).position(|i| {
            w += code_gap(rest, i) + measure(rest[i].1, scale, rest[i].0);
            w > width
        });
        // At least one character goes on each line.
        let Some(end) = over.map(|e| e.max(1)) else {
            out.push(rest);
            return out;
        };
        let space = rest[..end].iter().rposition(|r| r.0 == ' ');
        let end = space.filter(|&p| p >= end / 2).map_or(end, |p| p + 1);
        out.push(&rest[..end]);
        rest = &rest[end..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character is 7px wide, so lines read like a grid of columns.
    fn grid(text: &str, cols: usize, open: bool) -> Vec<Line> {
        lines(text, cols as f64 * 7.0, &|_| open, &|_, scale, _| 7.0 * scale)
    }

    /// Each line as text, with spaces where spans start further right.
    fn plain(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|l| {
                let mut s = String::new();
                for span in &l.spans {
                    let col = (span.x / (7.0 * l.scale)).round() as usize;
                    while s.chars().count() < col {
                        s.push(' ');
                    }
                    s += &span.text;
                }
                s
            })
            .collect()
    }

    #[test]
    fn styles_inline_text() {
        let l = grid("Use **this** and `that`, see [docs](http://x).", 80, false);
        let styles: Vec<_> = l[0].spans.iter().map(|s| (s.text.as_str(), s.style, s.x)).collect();
        assert_eq!(
            styles,
            [
                ("Use ", Style::Plain, 0.0),
                ("this", Style::Bold, 28.0),
                (" and ", Style::Plain, 56.0),
                ("that", Style::Code, 94.0),
                (", see ", Style::Plain, 125.0),
                ("docs", Style::Link, 167.0),
                (".", Style::Plain, 195.0)
            ]
        );
    }

    #[test]
    fn urls_written_out_are_links() {
        let l = grid("see https://x.y/a?b=1, or (http://z.w/c). Not `https://in.code` or xhttps://no", 200, false);
        let urls: Vec<_> = l[0].spans.iter().filter_map(|s| s.url.as_deref()).collect();
        assert_eq!(urls, ["https://x.y/a?b=1", "http://z.w/c"]);
        assert_eq!(bare_url("at https://en.wikipedia.org/wiki/A_(b)."), Some(("at ", "https://en.wikipedia.org/wiki/A_(b)")));
        assert_eq!(bare_url("https:// and http"), None);
    }

    #[test]
    fn references_to_issues_and_prs_are_links() {
        let l = grid("Fixes #12, see o/r#3 (and a-b/c.d#44). Not word#5, a/b/c#6, #7x, # 8 or `#9`. https://x.y/p#10 then #11", 200, false);
        let urls: Vec<_> = l[0].spans.iter().filter_map(|s| s.url.as_deref()).collect();
        assert_eq!(urls, ["#12", "o/r#3", "a-b/c.d#44", "https://x.y/p#10", "#11"]);
        assert_eq!(reference("#1"), Some(("", "#1")));
        assert_eq!(reference("&#39; and #x"), None);
    }

    #[test]
    fn comments_dont_show() {
        let shown = |md: &str| plain(&grid(md, 80, true));
        assert_eq!(shown("a <!-- inline --> b"), ["a  b"]);
        assert_eq!(shown("before\n\n<!-- a block -->\n\nafter"), ["before", "", "after"]);
        assert_eq!(shown("<!--\nseveral lines\n\nwith a gap\n-->\nafter"), ["after"]);
        assert_eq!(shown("- item <!-- note -->\n- two"), ["• item ", "• two"]);
        assert_eq!(shown("text\n<!-- right under text -->\nmore"), ["text", "", "more"], "it parts two paragraphs, as on GitHub");
        assert_eq!(shown("<details><summary>S</summary>\n<!-- hidden -->\nbody\n</details>"), ["▾ S", "", "body "]);
        assert_eq!(shown("`<!-- in code -->` stays"), ["<!-- in code --> stays"]);
        assert!(shown("<!-- never closed\nrest").is_empty(), "one left open hides the rest, as on GitHub");
    }

    #[test]
    fn links_keep_their_url() {
        let l = grid("see [docs](http://x) or [b](http://y)", 80, false);
        let urls: Vec<_> = l[0].spans.iter().map(|s| (s.text.as_str(), s.url.as_deref())).collect();
        assert_eq!(urls, [("see ", None), ("docs", Some("http://x")), (" or ", None), ("b", Some("http://y"))]);
    }

    #[test]
    fn images_get_lines_of_their_own() {
        let md = "Before ![alt](http://a.png) after\n\n<img width=\"1000\" height=\"500\" alt=\"x y\" src=\"http://b.png\" />";
        let l = grid(md, 80, false);
        assert_eq!(plain(&l), ["Before ", "", "", " after", "", ""], "alt text isn't shown");
        let images: Vec<_> = l.iter().filter_map(|l| l.image.as_ref()).map(|i| (i.url.as_str(), i.w, i.h)).collect();
        assert_eq!(images, [("http://a.png", 560.0, UNSIZED_IMAGE_H), ("http://b.png", 560.0, 280.0)], "shrunk to fit, keeping its shape");
        assert_eq!(l[5].height(), 280.0 + IMAGE_PAD);
    }

    #[test]
    fn blocks_are_separated_and_lists_indented() {
        let md = "## Summary\nSome text\nthat wraps.\n\n- one\n- two\n  1. nested\n\n```\nlet x = 1;\n```\n<!-- hidden -->\n> quoted";
        let l = grid(md, 80, false);
        assert_eq!(plain(&l), ["Summary", "", "Some text", "that wraps.", "", "• one", "• two", "   1. nested", "", "let x = 1;", "", "│ quoted"]);
        assert_eq!(l[0].scale, 1.2, "headings are bigger");
        assert_eq!(l[0].height(), (LINE_H * 1.2).round());
    }

    #[test]
    fn wraps_under_the_marker() {
        assert_eq!(plain(&grid("- aaaa bbbb cccc cccc dddd", 20, false)), ["• aaaa bbbb cccc ", "  cccc dddd"]);
    }

    #[test]
    fn tables_line_up_in_bordered_columns() {
        let md = "| File | Cover |\n|---|---:|\n| `a.py` | 90% |\n| long_name.py | 5% |\n\nafter";
        let l = grid(md, 80, false);
        let text: Vec<String> = plain(&l[..3]).iter().map(|s| s.trim_end().to_string()).collect();
        assert_eq!(text, [" File          Cover", " a.py          90%", " long_name.py  5%"]);
        let edges = l[0].edges.as_ref().unwrap();
        // Each column is its widest cell plus 8px either side.
        assert_eq!(edges.xs, [0.0, 100.0, 151.0]);
        assert!(edges.top && edges.bottom, "the header has a border under it");
        assert_eq!(l[0].spans[0].style, Style::Bold, "header cells are bold");
        assert!(!l[1].edges.as_ref().unwrap().bottom && l[2].edges.as_ref().unwrap().bottom);
        assert_eq!(plain(&l[3..]), ["", "after"]);
    }

    #[test]
    fn wide_tables_wrap_their_widest_column() {
        let md = "| a | b |\n|---|---|\n| x | one two three four five six |";
        let l = grid(md, 30, false);
        let text: Vec<String> = plain(&l).iter().map(|s| s.trim_end().to_string()).collect();
        assert_eq!(text, [" a  b", " x  one two three four five", "    six"]);
        assert!(l.iter().all(|line| *line.edges.as_ref().unwrap().xs.last().unwrap() <= 210.0), "fits in 30 columns");
    }

    #[test]
    fn fenced_code_in_a_known_language_is_coloured() {
        let l = grid("```rust\nlet x = 1;\n```", 80, false);
        let styles: Vec<_> = l[0].spans.iter().map(|s| (s.text.as_str(), s.style)).collect();
        assert_eq!(styles[0], ("let", Style::Syntax(Token::Keyword)));
        assert_eq!(styles.last(), Some(&(";", Style::Syntax(Token::Plain))));
    }

    #[test]
    fn html_shows_like_the_markdown_it_stands_for() {
        let md = "Bumps x.\n<details>\n<summary>Release &amp; notes</summary>\n<p><em>Sourced from <a href=\"https://x.y\">releases</a>.</em></p>\n<blockquote>\n<h2>v1.47.0</h2>\n<ul>\n<li>Add <code>String</code> for\n<code>Set</code>. (<a href=\"https://x.y/1\">#1</a>)</li>\n<li>Two</li>\n</ul>\n</blockquote>\n<p>... (truncated)</p>\n</details>\n<br />\n\nAfter.";
        assert_eq!(plain(&grid(md, 80, false)), ["Bumps x.", "", "▸ Release & notes", "", "After."]);
        let open = grid(md, 80, true);
        // The gaps around code add up to a column here and there.
        assert_eq!(
            plain(&open),
            ["Bumps x.", "", "▾ Release & notes", "", "Sourced from releases.", "", "│ v1.47.0", "", "│ • Add String  for Set . (#1)", "│ • Two", "", "... (truncated)", "", "After."]
        );
        let link = open[4].spans.iter().find(|s| s.text == "releases").unwrap();
        assert_eq!((link.style, link.url.as_deref()), (Style::Link, Some("https://x.y")));
        let code = open[8].spans.iter().find(|s| s.text == "String").unwrap();
        assert_eq!(code.style, Style::Code);
    }

    #[test]
    fn lines_know_where_they_were_written() {
        let md = "# Title\n\nfirst line that is long enough to wrap\nsecond\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```\nx\ny\n```\n- item";
        let lines = grid(md, 20, true);
        let src: Vec<(String, Option<(usize, usize)>)> = lines.iter().map(|l| (l.spans.iter().map(|s| s.text.as_str()).collect(), l.src)).collect();
        let at = |text: &str| src.iter().find(|(t, _)| t.contains(text)).map(|(_, src)| *src).unwrap();
        assert_eq!(at("Title"), Some((0, 0)));
        assert_eq!((at("first line"), at("to wrap"), at("second")), (Some((2, 2)), Some((2, 2)), Some((3, 3))), "a wrapped line is still one line");
        let table: Vec<_> = lines.iter().filter(|l| l.edges.is_some()).map(|l| l.src).collect();
        assert_eq!(table, [Some((5, 7)), Some((5, 7))], "a table is one piece, with the row that draws nothing");
        assert_eq!((at("x"), at("y")), (Some((9, 12)), Some((9, 12))), "so is a code block, with its fences");
        assert_eq!(at("item"), Some((13, 13)));
        let blanks: Vec<_> = src.iter().filter(|(t, _)| t.is_empty()).map(|(_, src)| *src).collect();
        assert_eq!(blanks, [Some((1, 1)), Some((4, 4)), Some((8, 8)), None], "a blank line shown is the blank line written, when one was");
        let hidden = grid("one\n<!-- note -->\n\n<details>\n<summary>More</summary>\n\ninside\n</details>\ntwo", 40, false);
        let units: Vec<_> = hidden.iter().map(|l| l.src).collect();
        assert_eq!(units, [Some((0, 1)), Some((2, 2)), Some((3, 7)), None, Some((8, 8))], "what shows as nothing rides with the line before it");
        let open = grid("<details>\n<summary>More</summary>\n\ninside\n</details>\ntwo", 40, true);
        let units: Vec<_> = open.iter().map(|l| l.src).collect();
        assert_eq!(units, [Some((0, 1)), Some((2, 2)), Some((3, 4)), None, Some((5, 5))], "an open one's parts are their own");
    }

    #[test]
    fn details_show_their_summary_and_open_on_request() {
        let md = "Passed\n<details>\n  <summary>Files <b>missing</b></summary>\n\n  # Diff\n- a.py\n\n</details>\n\n<details><summary>Details</summary>\n\nx\n</details>";
        assert_eq!(plain(&grid(md, 80, false)), ["Passed", "", "▸ Files missing", "▸ Details"]);
        assert_eq!(plain(&grid(md, 80, true)), ["Passed", "", "▾ Files missing", "", "Diff", "", "• a.py", "", "▾ Details", "", "x"]);
        let second = lines(md, 560.0, &|nth| nth == 1, &|_, scale, _| 7.0 * scale);
        assert_eq!(plain(&second), ["Passed", "", "▸ Files missing", "▾ Details", "", "x"], "each opens by itself");
        let summaries: Vec<Option<usize>> = second.iter().map(|line| line.details).collect();
        assert_eq!(summaries, [None, None, Some(0), Some(1), None, None]);
    }
}
