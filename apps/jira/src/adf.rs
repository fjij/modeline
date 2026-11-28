//! Jira's rich text, the Atlassian Document Format, as markdown, which the app draws. And plain text as a
//! document, which it writes. Pure.

use serde_json::{json, Value};

/// A document as markdown. What markdown can't say shows as plain text.
pub fn to_markdown(doc: &Value) -> String {
    blocks(children(doc)).join("\n\n")
}

/// Text as a document: a paragraph for each run of lines, with the line breaks kept.
pub fn from_text(text: &str) -> Value {
    let paragraph = |lines: &str| {
        let mut content = Vec::new();
        for line in lines.lines().filter(|line| !line.is_empty()) {
            if !content.is_empty() {
                content.push(json!({ "type": "hardBreak" }));
            }
            content.push(json!({ "type": "text", "text": line }));
        }
        json!({ "type": "paragraph", "content": content })
    };
    let paragraphs: Vec<Value> = text.replace('\r', "").split("\n\n").filter(|p| !p.trim().is_empty()).map(paragraph).collect();
    json!({ "type": "doc", "version": 1, "content": paragraphs })
}

fn children(node: &Value) -> &[Value] {
    node["content"].as_array().map_or(&[], Vec::as_slice)
}

fn kind(node: &Value) -> &str {
    node["type"].as_str().unwrap_or_default()
}

fn blocks(nodes: &[Value]) -> Vec<String> {
    nodes.iter().map(block).filter(|text| !text.is_empty()).collect()
}

/// `text` with `first` before its first line and `rest` before the others.
fn prefixed(text: &str, first: &str, rest: &str) -> String {
    text.lines().enumerate().map(|(i, line)| format!("{}{line}", if i == 0 { first } else { rest })).collect::<Vec<_>>().join("\n")
}

fn block(node: &Value) -> String {
    let kids = children(node);
    let attr = |name: &str| node["attrs"][name].as_str().unwrap_or_default();
    let text = || kids.iter().map(inline).collect::<String>();
    let inner = || blocks(kids).join("\n\n");
    // Each item under its marker, with what follows its first line indented to match.
    let items = |marker: &dyn Fn(usize, &Value) -> String| {
        let item = |(i, item): (usize, &Value)| {
            let marker = marker(i, item);
            let body = if kind(item) == "listItem" { blocks(children(item)).join("\n") } else { children(item).iter().map(inline).collect() };
            prefixed(&body, &marker, &" ".repeat(marker.len()))
        };
        kids.iter().enumerate().map(item).collect::<Vec<_>>().join("\n")
    };
    match kind(node) {
        "paragraph" => text(),
        "heading" => format!("{} {}", "#".repeat(node["attrs"]["level"].as_u64().unwrap_or(1) as usize), text()),
        "bulletList" | "decisionList" => items(&|_, _| "- ".into()),
        "orderedList" => items(&|i, _| format!("{}. ", node["attrs"]["order"].as_u64().unwrap_or(1) as usize + i)),
        "taskList" => items(&|_, item| format!("- [{}] ", if item["attrs"]["state"] == "DONE" { "x" } else { " " })),
        "codeBlock" => format!("```{}\n{}\n```", attr("language"), kids.iter().map(|k| k["text"].as_str().unwrap_or_default()).collect::<String>()),
        "blockquote" | "panel" => prefixed(&inner(), "> ", "> "),
        "rule" => "---".into(),
        "table" => table(kids),
        "mediaSingle" | "mediaGroup" => "*[attachment]*".into(),
        "expand" | "nestedExpand" => format!("<details>\n<summary>{}</summary>\n\n{}\n\n</details>", attr("title"), inner()),
        "blockCard" | "embedCard" => attr("url").into(),
        _ if kids.is_empty() => inline(node),
        _ => inner(),
    }
}

/// A table's rows as a markdown table, whose first row is its heading.
fn table(rows: &[Value]) -> String {
    let cell = |cell: &Value| blocks(children(cell)).join(" ").replace('\n', " ").replace('|', "\\|");
    let row = |row: &Value| format!("| {} |", children(row).iter().map(cell).collect::<Vec<_>>().join(" | "));
    let rule = rows.first().map(|first| format!("|{}", "---|".repeat(children(first).len())));
    rows.iter().take(1).map(row).chain(rule).chain(rows.iter().skip(1).map(row)).collect::<Vec<_>>().join("\n")
}

fn inline(node: &Value) -> String {
    let attr = |name: &str| node["attrs"][name].as_str().unwrap_or_default();
    match kind(node) {
        "text" => {
            let text = node["text"].as_str().unwrap_or_default().to_string();
            node["marks"].as_array().into_iter().flatten().fold(text, |text, mark| match kind(mark) {
                "code" => format!("`{text}`"),
                "strong" => format!("**{text}**"),
                "em" => format!("*{text}*"),
                "strike" => format!("~~{text}~~"),
                "link" => format!("[{text}]({})", mark["attrs"]["href"].as_str().unwrap_or_default()),
                _ => text,
            })
        }
        "hardBreak" => "\\\n".into(),
        "mention" => attr("text").into(),
        "emoji" => Some(attr("text")).filter(|text| !text.is_empty()).unwrap_or(attr("shortName")).into(),
        "inlineCard" => attr("url").into(),
        "status" => format!("`{}`", attr("text")),
        "date" => attr("timestamp").parse().map(day).unwrap_or_default(),
        "media" | "mediaInline" => "*[attachment]*".into(),
        _ => children(node).iter().map(inline).collect(),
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
}
