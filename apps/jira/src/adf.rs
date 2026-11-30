//! Jira's rich text, the Atlassian Document Format, and markdown, which the app draws and you write. A
//! document reads as markdown to show, or as markdown to edit, which goes back to a document without
//! losing what markdown can't say. Pure.
//!
//! The shapes of nodes and marks are from Atlassian's published schema (@atlaskit/adf-schema, full.json).

use std::cell::RefCell;

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use serde_json::{json, Value};

/// A document as markdown to show. What markdown can't say shows as plain text.
pub fn to_markdown(doc: &Value) -> String {
    blocks(children(doc), &Keep(None)).join("\n\n")
}

/// A document as markdown to edit, and the nodes of it that markdown can't say: a mention, an attachment, a
/// panel. Each of those shows in the markdown as a link to its place among them, like `[@Ana](adf:0)`, and
/// `from_markdown` puts the node back where its link is.
pub fn to_editable(doc: &Value) -> (String, Vec<Value>) {
    let keep = Keep(Some(RefCell::new(Vec::new())));
    let markdown = blocks(children(doc), &keep).join("\n\n");
    (markdown, keep.0.map(RefCell::into_inner).unwrap_or_default())
}

/// Text as a document, read as markdown with nothing kept from before. Text is always some document.
pub fn from_text(text: &str) -> Value {
    from_markdown(text, &[]).unwrap_or_else(|_| json!({ "type": "doc", "version": 1, "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": text }] }] }))
}

/// The nodes markdown can't say, when a document is read to be edited: None when it's read to show.
struct Keep(Option<RefCell<Vec<Value>>>);

impl Keep {
    fn editing(&self) -> bool {
        self.0.is_some()
    }

    /// Keeps `node` whole and gives the link that stands for it, labelled with what it shows as.
    fn link(&self, node: &Value, label: &str) -> String {
        let Some(kept) = &self.0 else { return label.to_string() };
        kept.borrow_mut().push(node.clone());
        format!("[{}](adf:{})", escaped(label).replace('\n', " "), kept.borrow().len() - 1)
    }
}

fn children(node: &Value) -> &[Value] {
    node["content"].as_array().map_or(&[], Vec::as_slice)
}

fn kind(node: &Value) -> &str {
    node["type"].as_str().unwrap_or_default()
}

/// Whether a node has marks of its own, like a paragraph's alignment, which markdown can't say.
fn marked(node: &Value) -> bool {
    node["marks"].as_array().is_some_and(|marks| !marks.is_empty())
}

fn blocks(nodes: &[Value], keep: &Keep) -> Vec<String> {
    let family = |node: &Value| match kind(node) {
        "bulletList" | "taskList" => 1,
        "orderedList" => 2,
        _ => 0,
    };
    let mut out = Vec::new();
    for (i, node) in nodes.iter().enumerate() {
        // To edit, two lists in a row are held apart by a comment, or markdown would read them as one.
        if keep.editing() && i > 0 && family(node) != 0 && family(node) == family(&nodes[i - 1]) {
            out.push(APART.to_string());
        }
        out.push(block(node, keep));
    }
    out.into_iter().filter(|text| !text.is_empty()).collect()
}

/// What holds two lists apart in markdown to edit. It isn't part of the text.
const APART: &str = "<!-- -->";

/// `text` with `first` before its first line and `rest` before the others.
fn prefixed(text: &str, first: &str, rest: &str) -> String {
    text.lines().enumerate().map(|(i, line)| format!("{}{line}", if i == 0 { first } else { rest })).collect::<Vec<_>>().join("\n")
}

/// The text of inline nodes. To edit, a line break is a new line, or `<br>` where a new line would end
/// the paragraph; and a line that would read as a heading, a list or a quote is escaped.
fn inlines(nodes: &[Value], keep: &Keep) -> String {
    if !keep.editing() {
        return nodes.iter().map(|node| inline(node, keep)).collect();
    }
    let broken = |i: usize| nodes.get(i).is_some_and(|node| kind(node) == "hardBreak");
    let piece = |(i, node): (usize, &Value)| match kind(node) {
        "hardBreak" if i == 0 || i + 1 == nodes.len() || broken(i + 1) => "<br>".to_string(),
        "hardBreak" => "\n".to_string(),
        _ => inline(node, keep),
    };
    let text: String = nodes.iter().enumerate().map(piece).collect();
    text.lines().map(line_escaped).collect::<Vec<_>>().join("\n")
}

/// A line of text that markdown would read as the start of a block, escaped so it stays text.
fn line_escaped(line: &str) -> String {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let after = &line[digits..];
    match () {
        _ if digits > 0 && (after.starts_with(". ") || after.starts_with(") ")) => format!("{}\\{after}", &line[..digits]),
        _ if line.starts_with('#') || line.starts_with('>') || line.starts_with("- ") || line.starts_with("+ ") || line.starts_with("---") || line.starts_with("===") => format!("\\{line}"),
        _ => line.to_string(),
    }
}

/// Text with what markdown would read as formatting escaped.
fn escaped(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let word = |i: usize| chars.get(i).is_some_and(|c| c.is_alphanumeric());
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let special = match c {
            '\\' | '`' | '*' | '[' | ']' | '<' | '|' => true,
            // An underscore inside a word is only an underscore.
            '_' => !(i > 0 && word(i - 1) && word(i + 1)),
            '~' => chars.get(i + 1) == Some(&'~'),
            '&' => word(i + 1) || chars.get(i + 1) == Some(&'#'),
            _ => false,
        };
        if special {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The words a kept node is labelled with: its text, cut short.
fn words(node: &Value) -> String {
    fn all(node: &Value, out: &mut String) {
        out.push_str(node["text"].as_str().unwrap_or_default());
        children(node).iter().for_each(|child| all(child, out));
    }
    let mut text = String::new();
    all(node, &mut text);
    let short: String = text.chars().take(40).collect();
    if short.len() < text.len() { format!("{short}…") } else { short }
}

fn block(node: &Value, keep: &Keep) -> String {
    let kids = children(node);
    let attr = |name: &str| node["attrs"][name].as_str().unwrap_or_default();
    let text = || inlines(kids, keep);
    let inner = || blocks(kids, keep).join("\n\n");
    // Each item under its marker, with what follows its first line indented to match.
    let items = |marker: &dyn Fn(usize, &Value) -> String| {
        let item = |(i, item): (usize, &Value)| {
            let marker = marker(i, item);
            let body = if kind(item) == "listItem" { item_blocks(children(item), keep) } else { inlines(children(item), keep) };
            prefixed(&body, &marker, &" ".repeat(marker.len()))
        };
        kids.iter().enumerate().map(item).collect::<Vec<_>>().join("\n")
    };
    // To edit, what markdown can't say is kept whole, on a line of its own.
    let whole = |label: String| keep.link(node, &label);
    let tasks_only = kids.iter().all(|item| kind(item) == "taskItem");
    match kind(node) {
        "paragraph" | "heading" if keep.editing() && marked(node) => whole(words(node)),
        "paragraph" => text(),
        "heading" => format!("{} {}", "#".repeat(node["attrs"]["level"].as_u64().unwrap_or(1) as usize), text()),
        "bulletList" => items(&|_, _| "- ".into()),
        "orderedList" => items(&|i, _| format!("{}. ", node["attrs"]["order"].as_u64().unwrap_or(1) as usize + i)),
        "taskList" if tasks_only || !keep.editing() => items(&|_, item| format!("- [{}] ", if item["attrs"]["state"] == "DONE" { "x" } else { " " })),
        "codeBlock" => {
            let code: String = kids.iter().map(|k| k["text"].as_str().unwrap_or_default()).collect();
            let fence = if code.contains("```") { "````" } else { "```" };
            format!("{fence}{}\n{code}\n{fence}", attr("language"))
        }
        "blockquote" => prefixed(&inner(), "> ", "> "),
        "rule" => "---".into(),
        "table" if !keep.editing() || plain_table(kids) => table(kids, keep),
        _ if keep.editing() => match kind(node) {
            "mediaSingle" | "mediaGroup" => whole("attachment".into()),
            "panel" | "expand" | "nestedExpand" => whole(format!("{}: {}", kind(node), Some(attr("title")).filter(|title| !title.is_empty()).map_or(words(node), str::to_string))),
            "blockCard" | "embedCard" => whole(attr("url").into()),
            other => whole(format!("{other}: {}", words(node))),
        },
        "decisionList" => items(&|_, _| "- ".into()),
        "panel" => prefixed(&inner(), "> ", "> "),
        "mediaSingle" | "mediaGroup" => "*[attachment]*".into(),
        "expand" | "nestedExpand" => format!("<details>\n<summary>{}</summary>\n\n{}\n\n</details>", attr("title"), inner()),
        "blockCard" | "embedCard" => attr("url").into(),
        _ if kids.is_empty() => inline(node, keep),
        _ => inner(),
    }
}

/// A list item's blocks, one under the other. To edit, an empty line goes before a block that markdown
/// would otherwise read as more of the paragraph above it.
fn item_blocks(nodes: &[Value], keep: &Keep) -> String {
    let joins = |node: &Value| match kind(node) {
        "bulletList" | "taskList" | "codeBlock" => true,
        "orderedList" => node["attrs"]["order"].as_u64().is_none_or(|first| first == 1),
        _ => false,
    };
    let mut out = String::new();
    for node in nodes {
        let text = block(node, keep);
        if !out.is_empty() && !text.is_empty() {
            out.push_str(if keep.editing() && !joins(node) { "\n\n" } else { "\n" });
        }
        out.push_str(&text);
    }
    out
}

/// Whether a table is one markdown can say: a row of headings, then rows of cells, each a line of text
/// that spans one column and one row.
fn plain_table(rows: &[Value]) -> bool {
    let one = |cell: &Value, name: &str| cell["attrs"][name].as_u64().is_none_or(|n| n == 1);
    let plain = |cell: &Value| one(cell, "colspan") && one(cell, "rowspan") && children(cell).len() <= 1 && children(cell).iter().all(|inside| kind(inside) == "paragraph" && !marked(inside));
    let row_of = |row: &Value, cells: &str| !children(row).is_empty() && children(row).iter().all(|cell| kind(cell) == cells && plain(cell));
    rows.first().is_some_and(|first| row_of(first, "tableHeader")) && rows.iter().skip(1).all(|row| row_of(row, "tableCell"))
}

/// A table's rows as a markdown table, whose first row is its heading.
fn table(rows: &[Value], keep: &Keep) -> String {
    let lines = |text: String| if keep.editing() { text.replace('\n', "<br>") } else { text.replace('\n', " ").replace('|', "\\|") };
    let cell = |cell: &Value| lines(blocks(children(cell), keep).join(" "));
    let row = |row: &Value| format!("| {} |", children(row).iter().map(cell).collect::<Vec<_>>().join(" | "));
    let rule = rows.first().map(|first| format!("|{}", "---|".repeat(children(first).len())));
    rows.iter().take(1).map(row).chain(rule).chain(rows.iter().skip(1).map(row)).collect::<Vec<_>>().join("\n")
}

/// The marks on text that markdown can say.
const MARKS: &[&str] = &["strong", "em", "strike", "link", "code"];

fn inline(node: &Value, keep: &Keep) -> String {
    let attr = |name: &str| node["attrs"][name].as_str().unwrap_or_default();
    // What the node shows as. To edit, it's kept whole behind a link that says so.
    let shown = |label: String| if keep.editing() { keep.link(node, &label) } else { label };
    match kind(node) {
        "text" => {
            let text = node["text"].as_str().unwrap_or_default();
            let marks = || node["marks"].as_array().into_iter().flatten();
            if keep.editing() && marks().any(|mark| !MARKS.contains(&kind(mark))) {
                return keep.link(node, text);
            }
            let href = marks().find(|mark| kind(mark) == "link").map(|mark| mark["attrs"]["href"].as_str().unwrap_or_default());
            let code = marks().any(|mark| kind(mark) == "code");
            // Markers hug the words: spaces at the ends stay outside them.
            let core = text.trim();
            let (lead, trail) = (&text[..text.len() - text.trim_start().len()], &text[text.trim_end().len()..]);
            if core.is_empty() {
                return text.to_string();
            }
            let plain = if keep.editing() && !code { escaped(core) } else { core.to_string() };
            let marked = marks().fold(plain, |text, mark| match kind(mark) {
                "code" if text.contains('`') => format!("`` {text} ``"),
                "code" => format!("`{text}`"),
                "strong" => format!("**{text}**"),
                "em" => format!("*{text}*"),
                "strike" => format!("~~{text}~~"),
                // A link that says its own address is written as the address.
                "link" if href == Some(core) && !code => core.to_string(),
                "link" => format!("[{text}]({})", href.unwrap_or_default()),
                _ => text,
            });
            format!("{lead}{marked}{trail}")
        }
        "hardBreak" => "\\\n".into(),
        "mention" => shown(attr("text").into()),
        "emoji" => shown(Some(attr("text")).filter(|text| !text.is_empty()).unwrap_or(attr("shortName")).into()),
        "inlineCard" => shown(attr("url").into()),
        "status" if keep.editing() => shown(attr("text").into()),
        "status" => format!("`{}`", attr("text")),
        "date" => shown(attr("timestamp").parse().map(day).unwrap_or_default()),
        "media" | "mediaInline" if keep.editing() => shown("attachment".into()),
        "media" | "mediaInline" => "*[attachment]*".into(),
        other if keep.editing() => shown(format!("{other}: {}", words(node))),
        _ => children(node).iter().map(|child| inline(child, keep)).collect(),
    }
}

/// The nodes that sit in a line of text. The rest are blocks.
const INLINE: &[&str] = &["text", "hardBreak", "mention", "emoji", "date", "status", "inlineCard", "mediaInline", "placeholder", "inlineExtension"];

/// A node being built from markdown: its kind, its attributes if it has any, and what's in it so far.
struct Open {
    kind: &'static str,
    attrs: Value,
    content: Vec<Value>,
    /// For a paragraph markdown didn't open itself: the text of a tight list item, or a table's cell.
    implied: bool,
}

/// Markdown as a document. `kept` are the nodes its `adf:` links stand for, from `to_editable`: each goes
/// back where its link is. Says what's wrong if a link names no node, if a node's link has gone (the edit
/// would drop a mention or an attachment without a word), or if a block is somewhere Jira won't have it.
pub fn from_markdown(markdown: &str, kept: &[Value]) -> Result<Value, String> {
    let mut made = Maker { open: vec![Open { kind: "doc", attrs: Value::Null, content: Vec::new(), implied: false }], marks: Vec::new(), kept, used: vec![false; kept.len()], keeping: None, ids: 0 };
    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES;
    for event in Parser::new_ext(&markdown.replace('\r', ""), options) {
        made.take(event)?;
    }
    made.settle()?;
    if let Some(gone) = (0..kept.len()).find(|&n| !made.used[n]) {
        let label = label_of(&kept[gone]);
        return Err(format!("This would drop {label}. Keep its link, (adf:{gone}), somewhere in the text"));
    }
    let doc = made.open.pop().map(|doc| doc.content).unwrap_or_default();
    Ok(json!({ "type": "doc", "version": 1, "content": doc }))
}

/// What a kept node is, in a few words, to say what an edit would lose.
fn label_of(node: &Value) -> String {
    let name = match kind(node) {
        "mention" => "the mention of".to_string(),
        "mediaSingle" | "mediaGroup" | "media" | "mediaInline" => return "an attachment".to_string(),
        "text" => "the formatted text".to_string(),
        other => format!("the {other}"),
    };
    let text = node["attrs"]["text"].as_str().map(str::to_string).unwrap_or_else(|| words(node));
    format!("{name} {text}").trim().to_string()
}

struct Maker<'a> {
    open: Vec<Open>,
    /// The marks on text from here on.
    marks: Vec<Value>,
    kept: &'a [Value],
    used: Vec<bool>,
    /// Inside the link that stands for a kept node: the node, whose label is passed over.
    keeping: Option<usize>,
    /// How many ids have been given to tasks.
    ids: usize,
}

impl Maker<'_> {
    fn top(&mut self) -> &mut Open {
        self.open.last_mut().expect("the document stays open")
    }

    fn start(&mut self, kind: &'static str, attrs: Value) {
        self.end_implied();
        self.open.push(Open { kind, attrs, content: Vec::new(), implied: false });
    }

    /// Closes a paragraph markdown didn't open, before what comes after its text.
    fn end_implied(&mut self) {
        if self.top().implied {
            let _ = self.end();
        }
    }

    /// Makes sure text has a paragraph, heading or code block to go in.
    fn in_line(&mut self) {
        if !["paragraph", "heading", "codeBlock"].contains(&self.top().kind) {
            self.open.push(Open { kind: "paragraph", attrs: Value::Null, content: Vec::new(), implied: true });
        }
    }

    fn push(&mut self, node: Value) {
        self.top().content.push(node);
    }

    /// Adds text with the marks that are on. Text beside text with the same marks joins it.
    fn text(&mut self, text: &str, marks: Vec<Value>) {
        if text.is_empty() {
            return;
        }
        self.in_line();
        let content = &mut self.top().content;
        match content.last_mut().filter(|last| kind(last) == "text" && last["marks"].as_array().cloned().unwrap_or_default() == marks) {
            Some(last) => last["text"] = json!(format!("{}{text}", last["text"].as_str().unwrap_or_default())),
            None if marks.is_empty() => content.push(json!({ "type": "text", "text": text })),
            None => content.push(json!({ "type": "text", "text": text, "marks": marks })),
        }
    }

    /// The marks that are on, in one order: the ones ADF lets go together.
    fn marks(&self) -> Vec<Value> {
        let mut marks = self.marks.clone();
        marks.sort_by_key(|mark| MARKS.iter().position(|name| *name == kind(mark)));
        marks.dedup_by_key(|mark| kind(mark).to_string());
        marks
    }

    /// Plain text, with the web addresses in it made links.
    fn prose(&mut self, text: &str) {
        let linked = self.marks.iter().any(|mark| kind(mark) == "link");
        let mut rest = text;
        while let Some(at) = rest.find("https://").or_else(|| rest.find("http://")).filter(|_| !linked) {
            let end = rest[at..].find(|c: char| c.is_whitespace() || c == '<' || c == '>').map_or(rest.len(), |end| at + end);
            let url = rest[at..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '\'', '"']);
            if url.len() <= "https://".len() {
                break;
            }
            self.text(&rest[..at], self.marks());
            let mut marks = self.marks.clone();
            marks.push(json!({ "type": "link", "attrs": { "href": url } }));
            marks.sort_by_key(|mark| MARKS.iter().position(|name| *name == kind(mark)));
            self.text(url, marks);
            rest = &rest[at + url.len()..];
        }
        self.text(rest, self.marks());
    }

    fn mark(&mut self, mark: Value) {
        self.marks.push(mark);
    }

    fn unmark(&mut self, name: &str) {
        if let Some(at) = self.marks.iter().rposition(|mark| kind(mark) == name) {
            self.marks.remove(at);
        }
    }

    fn take(&mut self, event: Event) -> Result<(), String> {
        match event {
            Event::Start(Tag::Link { dest_url, .. }) if dest_url.starts_with("adf:") => {
                let n = dest_url[4..].parse::<usize>().ok().filter(|&n| n < self.kept.len());
                self.keeping = Some(n.ok_or(format!("({dest_url}) stands for nothing this text had: take the link out"))?);
            }
            Event::End(TagEnd::Link) if self.keeping.is_some() => {
                let n = self.keeping.take().unwrap_or_default();
                self.used[n] = true;
                self.in_line();
                self.push(self.kept[n].clone());
            }
            // The label of a kept node's link is only for reading.
            _ if self.keeping.is_some() => {}
            Event::Start(tag) => match tag {
                Tag::Paragraph => self.start("paragraph", Value::Null),
                Tag::Heading { level, .. } => self.start("heading", json!({ "level": level as u8 })),
                Tag::BlockQuote(_) => self.start("blockquote", Value::Null),
                Tag::CodeBlock(CodeBlockKind::Fenced(language)) if !language.is_empty() => self.start("codeBlock", json!({ "language": language.split_whitespace().next().unwrap_or_default() })),
                Tag::CodeBlock(_) => self.start("codeBlock", Value::Null),
                Tag::List(Some(first)) => self.start("orderedList", json!({ "order": first })),
                Tag::List(None) => self.start("bulletList", Value::Null),
                Tag::Item => self.start("listItem", Value::Null),
                Tag::Table(_) => self.start("table", json!({ "isNumberColumnEnabled": false, "layout": "default" })),
                Tag::TableHead => self.start("tableHead", Value::Null),
                Tag::TableRow => self.start("tableRow", Value::Null),
                Tag::TableCell => {
                    let heading = self.top().kind == "tableHead";
                    self.start(if heading { "tableHeader" } else { "tableCell" }, json!({}));
                }
                Tag::Emphasis => self.mark(json!({ "type": "em" })),
                Tag::Strong => self.mark(json!({ "type": "strong" })),
                Tag::Strikethrough => self.mark(json!({ "type": "strike" })),
                // A picture can't be uploaded from here: it goes as a link to it.
                Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => self.mark(json!({ "type": "link", "attrs": { "href": dest_url.to_string() } })),
                _ => {}
            },
            Event::End(end) => match end {
                TagEnd::Emphasis => self.unmark("em"),
                TagEnd::Strong => self.unmark("strong"),
                TagEnd::Strikethrough => self.unmark("strike"),
                TagEnd::Link | TagEnd::Image => self.unmark("link"),
                // HTML opens nothing: it's text.
                TagEnd::HtmlBlock => self.end_implied(),
                _ => {
                    self.end_implied();
                    self.end()?;
                }
            },
            Event::Text(text) if self.top().kind == "codeBlock" => self.text(&text, Vec::new()),
            Event::Text(text) => self.prose(&text),
            // Code takes a link with it, and nothing else.
            Event::Code(code) => {
                let marks = self.marks().into_iter().filter(|mark| kind(mark) == "link").chain([json!({ "type": "code" })]).collect();
                self.text(&code, marks);
            }
            // A new line in what you write is a new line in Jira.
            Event::SoftBreak | Event::HardBreak => {
                self.in_line();
                self.push(json!({ "type": "hardBreak" }));
            }
            Event::InlineHtml(html) if html.to_lowercase().replace([' ', '/'], "") == "<br>" => {
                self.in_line();
                self.push(json!({ "type": "hardBreak" }));
            }
            Event::Html(html) if html.trim() == APART => self.end_implied(),
            Event::Html(html) | Event::InlineHtml(html) => self.text(html.trim_end_matches('\n'), self.marks()),
            Event::Rule => {
                self.end_implied();
                self.push(json!({ "type": "rule" }));
            }
            Event::TaskListMarker(done) => self.top().attrs = json!({ "task": done }),
            _ => {}
        }
        Ok(())
    }

    /// Closes what's still open at the end.
    fn settle(&mut self) -> Result<(), String> {
        while self.open.len() > 1 {
            self.end()?;
        }
        Ok(())
    }

    /// Closes the innermost open node, into the one around it.
    fn end(&mut self) -> Result<(), String> {
        let Some(Open { kind: name, attrs, mut content, .. }) = self.open.pop() else { return Ok(()) };
        // A task's mark comes inside its paragraph when the list is loose: it's the item's.
        if name == "paragraph" && attrs.get("task").is_some() && self.top().kind == "listItem" {
            self.top().attrs = attrs.clone();
        }
        let block = |node: &Value| !INLINE.contains(&kind(node));
        let node = match name {
            "paragraph" | "heading" if content.iter().any(block) => {
                // A kept block stands alone, on a line of its own.
                if content.len() > 1 {
                    let what = label_of(content.iter().find(|node| block(node)).unwrap_or(&Value::Null));
                    return Err(format!("Put {what} on a line of its own, with an empty line before and after"));
                }
                content.remove(0)
            }
            "paragraph" | "heading" => {
                while content.last().is_some_and(|last| kind(last) == "hardBreak") {
                    content.pop();
                }
                if content.is_empty() {
                    return Ok(());
                }
                if name == "heading" { json!({ "type": name, "attrs": attrs, "content": content }) } else { json!({ "type": name, "content": content }) }
            }
            "codeBlock" => {
                let code = content.first().and_then(|text| text["text"].as_str()).unwrap_or_default().trim_end_matches('\n').to_string();
                let content = if code.is_empty() { json!([]) } else { json!([{ "type": "text", "text": code }]) };
                if attrs.is_null() { json!({ "type": name, "content": content }) } else { json!({ "type": name, "attrs": attrs, "content": content }) }
            }
            "listItem" => {
                let content = held(content, &["paragraph", "bulletList", "orderedList", "taskList", "codeBlock", "mediaSingle"], "A list item")?;
                let content = if content.is_empty() { vec![json!({ "type": "paragraph", "content": [] })] } else { content };
                json!({ "type": name, "content": content, "task": attrs.get("task").cloned().unwrap_or(Value::Null) })
            }
            "bulletList" | "orderedList" => self.list(name, attrs, content),
            "blockquote" => json!({ "type": name, "content": held(content, &["paragraph", "bulletList", "orderedList", "codeBlock", "mediaSingle", "mediaGroup"], "A quote")? }),
            "tableHead" => json!({ "type": "tableRow", "content": content }),
            "tableHeader" | "tableCell" => {
                let content = if content.is_empty() { vec![json!({ "type": "paragraph", "content": [] })] } else { content };
                json!({ "type": name, "attrs": attrs, "content": content })
            }
            _ if attrs.is_null() => json!({ "type": name, "content": content }),
            _ => json!({ "type": name, "attrs": attrs, "content": content }),
        };
        self.push(node);
        Ok(())
    }

    /// A list of items: a task list if each item is a task of one line, as Jira's tasks are. Otherwise a
    /// task's mark stays in its text.
    fn list(&mut self, name: &str, attrs: Value, mut items: Vec<Value>) -> Value {
        let task = |item: &Value| item["task"].as_bool();
        let line = |item: &Value| children(item).len() == 1 && kind(&children(item)[0]) == "paragraph";
        if items.iter().all(|item| task(item).is_some() && line(item)) {
            let mut id = || {
                self.ids += 1;
                format!("task-{}", self.ids)
            };
            let list = id();
            let items: Vec<Value> = items.iter().map(|item| json!({ "type": "taskItem", "attrs": { "localId": id(), "state": if task(item) == Some(true) { "DONE" } else { "TODO" } }, "content": item["content"][0]["content"] })).collect();
            return json!({ "type": "taskList", "attrs": { "localId": list }, "content": items });
        }
        for item in &mut items {
            if let (Some(done), Some(text)) = (task(item), item["content"][0]["content"].as_array_mut()) {
                let mark = if done { "[x] " } else { "[ ] " };
                match text.first_mut().filter(|first| kind(first) == "text" && first.get("marks").is_none()) {
                    Some(first) => first["text"] = json!(format!("{mark}{}", first["text"].as_str().unwrap_or_default())),
                    None => text.insert(0, json!({ "type": "text", "text": mark })),
                }
            }
            if let Some(item) = item.as_object_mut() {
                item.remove("task");
            }
        }
        if attrs.is_null() { json!({ "type": name, "content": items }) } else { json!({ "type": name, "attrs": attrs, "content": items }) }
    }
}

/// The blocks a list item or a quote holds, as Jira will have them: only the kinds in `allowed`. A heading
/// becomes a bold line and a quote gives up what's in it; anything else is turned down, in `what`'s name.
fn held(content: Vec<Value>, allowed: &[&str], what: &str) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    for node in content {
        match kind(&node) {
            name if allowed.contains(&name) => out.push(node),
            "heading" => {
                let bold = |text: &Value| {
                    let mut text = text.clone();
                    let marks: Vec<Value> = [json!({ "type": "strong" })].into_iter().chain(text["marks"].as_array().cloned().unwrap_or_default().into_iter().filter(|mark| kind(mark) != "strong")).collect();
                    if kind(&text) == "text" && !marks.iter().any(|mark| kind(mark) == "code") {
                        text["marks"] = json!(marks);
                    }
                    text
                };
                out.push(json!({ "type": "paragraph", "content": children(&node).iter().map(bold).collect::<Vec<_>>() }));
            }
            "blockquote" => out.extend(held(children(&node).to_vec(), allowed, what)?),
            other => return Err(format!("{what} can't hold a {}: Jira won't take it there", readable(other))),
        }
    }
    Ok(out)
}

/// A node's kind in plain words.
fn readable(kind: &str) -> String {
    match kind {
        "rule" => "line across".into(),
        "taskList" => "task list".into(),
        "codeBlock" => "code block".into(),
        other => other.to_string(),
    }
}

/// The day a time in milliseconds falls on, as 2026-11-25.
fn day(ms: i64) -> String {
    // Days since 1970 to a date, counting from March so a leap day ends its year.
    let z = ms.div_euclid(86_400_000) + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    format!("{}-{m:02}-{d:02}", yoe + era * 400 + i64::from(m <= 2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Value {
        json!({ "type": "text", "text": text })
    }

    fn node(kind: &str, content: Vec<Value>) -> Value {
        json!({ "type": kind, "content": content })
    }

    #[test]
    fn marks_and_inline_nodes_become_markdown() {
        let bold = json!({ "type": "text", "text": "bold", "marks": [{ "type": "strong" }] });
        let link = json!({ "type": "text", "text": "docs", "marks": [{ "type": "link", "attrs": { "href": "https://x.y" } }] });
        let mention = json!({ "type": "mention", "attrs": { "id": "1", "text": "@Ana" } });
        let date = json!({ "type": "date", "attrs": { "timestamp": "1764028800000" } });
        let doc = node("doc", vec![node("paragraph", vec![text("A "), bold, text(" and "), link, text(" for "), mention, text(" by "), date])]);
        assert_eq!(to_markdown(&doc), "A **bold** and [docs](https://x.y) for @Ana by 2025-11-25");
    }

    #[test]
    fn blocks_are_set_apart_and_lists_nest() {
        let item = |kids: Vec<Value>| node("listItem", kids);
        let nested = node("orderedList", vec![item(vec![node("paragraph", vec![text("deep")])])]);
        let list = node("bulletList", vec![item(vec![node("paragraph", vec![text("one")]), nested]), item(vec![node("paragraph", vec![text("two")])])]);
        let heading = json!({ "type": "heading", "attrs": { "level": 2 }, "content": [text("Plan")] });
        let code = json!({ "type": "codeBlock", "attrs": { "language": "rust" }, "content": [text("let x = 1;")] });
        let quote = node("blockquote", vec![node("paragraph", vec![text("said")])]);
        let doc = node("doc", vec![heading, list, code, quote, json!({ "type": "rule" })]);
        assert_eq!(to_markdown(&doc), "## Plan\n\n- one\n  1. deep\n- two\n\n```rust\nlet x = 1;\n```\n\n> said\n\n---");
    }

    #[test]
    fn tables_and_tasks_read_as_markdown() {
        let cell = |kind: &str, s: &str| node(kind, vec![node("paragraph", vec![text(s)])]);
        let table = node("table", vec![node("tableRow", vec![cell("tableHeader", "File"), cell("tableHeader", "Cover")]), node("tableRow", vec![cell("tableCell", "a|b"), cell("tableCell", "90%")])]);
        let task = |state: &str, s: &str| json!({ "type": "taskItem", "attrs": { "state": state }, "content": [text(s)] });
        let doc = node("doc", vec![table, node("taskList", vec![task("DONE", "tests"), task("TODO", "docs")])]);
        assert_eq!(to_markdown(&doc), "| File | Cover |\n|---|---|\n| a\\|b | 90% |\n\n- [x] tests\n- [ ] docs");
    }

    #[test]
    fn text_becomes_paragraphs_with_their_line_breaks() {
        let doc = from_text("one\ntwo\n\n\nthree\n");
        assert_eq!(doc["content"].as_array().unwrap().len(), 2);
        assert_eq!(doc["content"][0]["content"], json!([text("one"), { "type": "hardBreak" }, text("two")]));
        assert_eq!(to_markdown(&doc), "one\\\ntwo\n\nthree");
        assert_eq!(from_text("  \n")["content"], json!([]));
    }

    fn marked(text: &str, marks: &[&str]) -> Value {
        json!({ "type": "text", "text": text, "marks": marks.iter().map(|mark| json!({ "type": mark })).collect::<Vec<_>>() })
    }

    fn para(content: Vec<Value>) -> Value {
        node("paragraph", content)
    }

    fn doc(content: Vec<Value>) -> Value {
        json!({ "type": "doc", "version": 1, "content": content })
    }

    #[test]
    fn each_markdown_construct_becomes_its_node() {
        let made = |markdown: &str| from_markdown(markdown, &[]).unwrap()["content"].clone();
        let link = json!({ "type": "text", "text": "docs", "marks": [{ "type": "link", "attrs": { "href": "https://x.y" } }] });
        assert_eq!(made("A **bold** *slanted* ~~gone~~ `code` [docs](https://x.y)"), json!([para(vec![text("A "), marked("bold", &["strong"]), text(" "), marked("slanted", &["em"]), text(" "), marked("gone", &["strike"]), text(" "), marked("code", &["code"]), text(" "), link])]));
        assert_eq!(made("***both***")[0]["content"], json!([marked("both", &["strong", "em"])]), "marks come in one order");
        assert_eq!(made("**`x`**")[0]["content"], json!([marked("x", &["code"])]), "code takes no other mark, as Jira has it");
        let bare = json!({ "type": "text", "text": "https://a.b/c", "marks": [{ "type": "link", "attrs": { "href": "https://a.b/c" } }] });
        assert_eq!(made("see https://a.b/c.")[0]["content"], json!([text("see "), bare, text(".")]), "a bare address is a link");
        assert_eq!(made("one\ntwo\n\nthree"), json!([para(vec![text("one"), json!({ "type": "hardBreak" }), text("two")]), para(vec![text("three")])]), "a new line stays a new line");
        assert_eq!(made("## Plan"), json!([{ "type": "heading", "attrs": { "level": 2 }, "content": [text("Plan")] }]));
        let item = |kids: Vec<Value>| node("listItem", kids);
        let nested = json!({ "type": "orderedList", "attrs": { "order": 3 }, "content": [item(vec![para(vec![text("deep")])])] });
        assert_eq!(made("- one\n\n  3. deep\n- two"), json!([node("bulletList", vec![item(vec![para(vec![text("one")]), nested]), item(vec![para(vec![text("two")])])])]));
        let task = |id: &str, state: &str, s: &str| json!({ "type": "taskItem", "attrs": { "localId": id, "state": state }, "content": [text(s)] });
        assert_eq!(made("- [x] tests\n- [ ] docs"), json!([{ "type": "taskList", "attrs": { "localId": "task-1" }, "content": [task("task-2", "DONE", "tests"), task("task-3", "TODO", "docs")] }]));
        assert_eq!(made("- [x] done\n- plain")[0]["content"][0]["content"][0]["content"], json!([text("[x] done")]), "a task among plain items stays text");
        assert_eq!(made("```rust\nlet x = 1;\n\nx\n```"), json!([{ "type": "codeBlock", "attrs": { "language": "rust" }, "content": [text("let x = 1;\n\nx")] }]));
        assert_eq!(made("> said\n> - so"), json!([node("blockquote", vec![para(vec![text("said")]), node("bulletList", vec![item(vec![para(vec![text("so")])])])])]));
        assert_eq!(made("above\n\n---\n\nbelow")[1], json!({ "type": "rule" }));
        let cell = |kind: &str, s: &str| json!({ "type": kind, "attrs": {}, "content": [para(vec![text(s)])] });
        let table = json!({ "type": "table", "attrs": { "isNumberColumnEnabled": false, "layout": "default" }, "content": [node("tableRow", vec![cell("tableHeader", "File"), cell("tableHeader", "Cover")]), node("tableRow", vec![cell("tableCell", "a|b"), cell("tableCell", "90%")])] });
        assert_eq!(made("| File | Cover |\n|---|---|\n| a\\|b | 90% |"), json!([table]));
        assert_eq!(made("> # Loud")[0]["content"], json!([para(vec![marked("Loud", &["strong"])])]), "a quote takes a heading as a bold line");
        assert!(from_markdown("- one\n\n  ---", &[]).unwrap_err().contains("A list item can't hold a line across"));
        assert_eq!(made(""), json!([]));
    }

    #[test]
    fn a_document_goes_to_markdown_and_back_unchanged() {
        let item = |kids: Vec<Value>| node("listItem", kids);
        let link = json!({ "type": "text", "text": "the runbook", "marks": [{ "type": "link", "attrs": { "href": "https://example.com/runbook" } }] });
        let mention = json!({ "type": "mention", "attrs": { "id": "u-1", "text": "@Ana Diaz", "accessLevel": "" } });
        let status = json!({ "type": "status", "attrs": { "text": "IN REVIEW", "color": "blue", "localId": "s1" } });
        let colored = json!({ "type": "text", "text": "red words", "marks": [{ "type": "textColor", "attrs": { "color": "#ff0000" } }] });
        let media = json!({ "type": "mediaSingle", "attrs": { "layout": "center" }, "content": [{ "type": "media", "attrs": { "id": "m-1", "type": "file", "collection": "c" } }] });
        let panel = json!({ "type": "panel", "attrs": { "panelType": "info" }, "content": [para(vec![text("Mind the gap")])] });
        let expand = json!({ "type": "expand", "attrs": { "title": "Logs" }, "content": [para(vec![text("timeout")])] });
        let centred = json!({ "type": "paragraph", "marks": [{ "type": "alignment", "attrs": { "align": "center" } }], "content": [text("In the middle")] });
        let cell = |kind: &str, s: &str| json!({ "type": kind, "attrs": {}, "content": [para(vec![text(s)])] });
        let table = json!({ "type": "table", "attrs": { "isNumberColumnEnabled": false, "layout": "default" }, "content": [node("tableRow", vec![cell("tableHeader", "Size")]), node("tableRow", vec![cell("tableCell", "1 GB")])] });
        let wide = json!({ "type": "table", "content": [node("tableRow", vec![json!({ "type": "tableCell", "attrs": { "colspan": 2 }, "content": [para(vec![text("wide")])] })])] });
        let task = |id: &str, state: &str, s: &str| json!({ "type": "taskItem", "attrs": { "localId": id, "state": state }, "content": [text(s)] });
        let original = doc(vec![
            json!({ "type": "heading", "attrs": { "level": 2 }, "content": [text("Why")] }),
            para(vec![text("Uploads over "), marked("2 GB", &["strong"]), text(" fail with a "), marked("time_out", &["code"]), text(". See "), link, text(" and ask "), mention.clone(), text(" "), json!({ "type": "emoji", "attrs": { "shortName": ":fire:", "text": "🔥" } }), text(", now "), status, text(" since "), json!({ "type": "date", "attrs": { "timestamp": "1764028800000" } }), text(": "), colored, text(".")]),
            para(vec![text("1. not a list, 2 * 3 * 4, a_b and _c_, [x], <tag> & &amp;"), json!({ "type": "hardBreak" }), text("# nor a heading")]),
            node("bulletList", vec![item(vec![para(vec![text("retry")])]), item(vec![para(vec![text("raise the limit")]), json!({ "type": "orderedList", "attrs": { "order": 1 }, "content": [item(vec![para(vec![text("in staging")])])] })])]),
            json!({ "type": "taskList", "attrs": { "localId": "task-1" }, "content": [task("task-2", "DONE", "tests"), task("task-3", "TODO", "docs")] }),
            json!({ "type": "codeBlock", "attrs": { "language": "python" }, "content": [text("def upload(path):\n    return retry(send, path)")] }),
            node("blockquote", vec![para(vec![text("said")])]),
            json!({ "type": "rule" }),
            table,
            wide,
            media,
            panel,
            expand,
            centred,
            json!({ "type": "blockCard", "attrs": { "url": "https://example.com/card" } }),
        ]);
        let (markdown, kept) = to_editable(&original);
        assert_eq!(kept.len(), 11, "{markdown}");
        assert!(markdown.contains("ask [@Ana Diaz](adf:0)") && markdown.contains("\n\n[attachment](adf:6)\n\n") && markdown.contains("[panel: Mind the gap](adf:7)"), "{markdown}");
        let back = from_markdown(&markdown, &kept).unwrap();
        for (i, (was, now)) in original["content"].as_array().unwrap().iter().zip(back["content"].as_array().unwrap()).enumerate() {
            assert_eq!(now, was, "block {i} of\n{markdown}");
        }
        assert_eq!(back, original);
        // The text around what's kept can change, and what's kept can move.
        let edited = markdown.replace("Uploads over", "Big uploads over").replace("ask [@Ana Diaz](adf:0)", "ask someone, or [@Ana Diaz](adf:0)");
        let again = from_markdown(&edited, &kept).unwrap();
        assert_eq!((again["content"][1]["content"][0].clone(), again["content"][10].clone()), (text("Big uploads over "), original["content"][10].clone()));
        assert!(again["content"][1]["content"].as_array().unwrap().contains(&mention));
    }

    #[test]
    fn an_edit_that_would_lose_something_is_turned_down() {
        let mention = json!({ "type": "mention", "attrs": { "id": "u-1", "text": "@Ana Diaz" } });
        let media = json!({ "type": "mediaSingle", "attrs": { "layout": "center" }, "content": [{ "type": "media", "attrs": { "id": "m-1", "type": "file", "collection": "c" } }] });
        let (markdown, kept) = to_editable(&doc(vec![para(vec![text("Ask "), mention]), media]));
        assert_eq!(markdown, "Ask [@Ana Diaz](adf:0)\n\n[attachment](adf:1)");
        assert_eq!(from_markdown("Ask\n\n[attachment](adf:1)", &kept), Err("This would drop the mention of @Ana Diaz. Keep its link, (adf:0), somewhere in the text".into()));
        assert_eq!(from_markdown("Ask [@Ana Diaz](adf:0)", &kept), Err("This would drop an attachment. Keep its link, (adf:1), somewhere in the text".into()));
        assert!(from_markdown("Ask [@Ana Diaz](adf:0) [x](adf:7)\n\n[attachment](adf:1)", &kept).unwrap_err().contains("stands for nothing"));
        assert!(from_markdown("Ask [@Ana Diaz](adf:0) and see [attachment](adf:1)", &kept).unwrap_err().contains("Put an attachment on a line of its own"));
    }
}
