//! A small syntax highlighter: comments, strings, numbers, keywords, type names and function calls, one line at
//! a time. It doesn't parse, so it's fooled now and then, but it's tiny, fast and the same in every language.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Token {
    #[default]
    Plain,
    Keyword,
    String,
    Comment,
    Number,
    /// A capitalised name, which is a type in most languages.
    Type,
    /// A name followed by `(`, or by `!(` in Rust.
    Function,
}

pub struct Lang {
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    /// Each string's quote, longest first, and whether it can run over lines.
    strings: &'static [(&'static str, bool)],
    keywords: &'static [&'static str],
    /// Keywords match in any case, as in SQL.
    any_case: bool,
}

/// What's still open at the end of a line: a block comment, or a string (by its index in `Lang::strings`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Code,
    Comment,
    String(usize),
}

const RUST: Lang = Lang {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[("\"", true)],
    keywords: &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn", "for", "if",
        "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super",
        "trait", "true", "type", "unsafe", "use", "where", "while",
    ],
    any_case: false,
};

const PYTHON: Lang = Lang {
    line_comments: &["#"],
    block_comment: None,
    strings: &[("\"\"\"", true), ("'''", true), ("\"", false), ("'", false)],
    keywords: &[
        "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else",
        "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "match", "case", "nonlocal", "not", "or",
        "pass", "raise", "return", "self", "try", "while", "with", "yield",
    ],
    any_case: false,
};

const GO: Lang = Lang {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[("`", true), ("\"", false), ("'", false)],
    keywords: &[
        "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "false", "for", "func", "go", "goto",
        "if", "import", "interface", "map", "nil", "package", "range", "return", "select", "struct", "switch", "true", "type", "var",
    ],
    any_case: false,
};

const JS: Lang = Lang {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[("`", true), ("\"", false), ("'", false)],
    keywords: &[
        "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "default", "delete", "do", "else", "enum",
        "export", "extends", "false", "finally", "for", "from", "function", "if", "implements", "import", "in", "instanceof",
        "interface", "let", "new", "null", "of", "private", "protected", "public", "readonly", "return", "static", "super", "switch",
        "this", "throw", "true", "try", "type", "typeof", "undefined", "var", "void", "while", "yield",
    ],
    any_case: false,
};

const C: Lang = Lang {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[("\"", false), ("'", false)],
    keywords: &[
        "auto", "bool", "break", "case", "char", "class", "const", "constexpr", "continue", "default", "delete", "do", "double",
        "else", "enum", "extern", "false", "float", "for", "if", "include", "inline", "int", "long", "namespace", "new", "nullptr",
        "private", "protected", "public", "return", "short", "signed", "sizeof", "static", "struct", "switch", "template", "this",
        "true", "typedef", "typename", "union", "unsigned", "using", "virtual", "void", "while",
    ],
    any_case: false,
};

const SHELL: Lang = Lang {
    line_comments: &["#"],
    block_comment: None,
    strings: &[("\"", false), ("'", false)],
    keywords: &[
        "case", "do", "done", "elif", "else", "esac", "export", "fi", "for", "function", "if", "in", "local", "return", "set", "then",
        "until", "while", "end", "begin", "and", "or", "not",
    ],
    any_case: false,
};

const YAML: Lang = Lang {
    line_comments: &["#"],
    block_comment: None,
    strings: &[("\"", false), ("'", false)],
    keywords: &["true", "false", "null", "yes", "no", "on", "off"],
    any_case: false,
};

const HCL: Lang = Lang {
    line_comments: &["#", "//"],
    block_comment: Some(("/*", "*/")),
    strings: &[("\"", false)],
    keywords: &[
        "resource", "data", "variable", "output", "locals", "module", "provider", "terraform", "for_each", "count", "depends_on",
        "lifecycle", "dynamic", "for", "in", "if", "true", "false", "null",
    ],
    any_case: false,
};

const SQL: Lang = Lang {
    line_comments: &["--"],
    block_comment: Some(("/*", "*/")),
    strings: &[("'", false), ("\"", false)],
    keywords: &[
        "select", "from", "where", "and", "or", "not", "insert", "into", "values", "update", "set", "delete", "create", "table",
        "drop", "alter", "add", "join", "left", "right", "inner", "outer", "on", "group", "by", "order", "having", "limit", "as",
        "distinct", "union", "all", "case", "when", "then", "else", "end", "null", "is", "in", "exists", "with", "primary", "key",
        "index", "default", "true", "false",
    ],
    any_case: true,
};

const JSON: Lang = Lang { line_comments: &[], block_comment: None, strings: &[("\"", false)], keywords: &["true", "false", "null"], any_case: false };

const TOML: Lang = Lang {
    line_comments: &["#"],
    block_comment: None,
    strings: &[("\"\"\"", true), ("'''", true), ("\"", false), ("'", false)],
    keywords: &["true", "false"],
    any_case: false,
};

const NIX: Lang = Lang {
    line_comments: &["#"],
    block_comment: Some(("/*", "*/")),
    strings: &[("''", true), ("\"", true)],
    keywords: &["let", "in", "with", "rec", "inherit", "if", "then", "else", "assert", "import", "true", "false", "null"],
    any_case: false,
};

/// The language a file is in, by its extension or name.
pub fn for_path(path: &str) -> Option<&'static Lang> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.').map_or(name, |(_, ext)| ext);
    named(if name == "Dockerfile" || name == "Makefile" { "sh" } else { ext })
}

/// The language a markdown code block names, or a file extension.
pub fn named(name: &str) -> Option<&'static Lang> {
    Some(match name.to_ascii_lowercase().as_str() {
        "rs" | "rust" => &RUST,
        "py" | "pyi" | "python" | "bzl" | "bazel" | "build" => &PYTHON,
        "go" => &GO,
        "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "javascript" | "typescript" => &JS,
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "cu" | "proto" => &C,
        "sh" | "bash" | "zsh" | "fish" | "shell" | "console" => &SHELL,
        "yml" | "yaml" => &YAML,
        "tf" | "tfvars" | "hcl" | "terraform" => &HCL,
        "sql" => &SQL,
        "json" | "jsonc" => &JSON,
        "toml" => &TOML,
        "nix" => &NIX,
        _ => return None,
    })
}

/// Each character's token in a line, carrying `state` from the line before to the next.
pub fn line(lang: &Lang, text: &str, state: &mut State) -> Vec<Token> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = vec![Token::Plain; chars.len()];
    let at = |i: usize, s: &str| s.chars().enumerate().all(|(k, c)| chars.get(i + k) == Some(&c));
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let mut i = 0;
    while i < chars.len() {
        let start = i;
        let token = match *state {
            State::Comment => {
                let end = lang.block_comment.map_or("", |(_, end)| end);
                match (i..chars.len()).find(|&j| at(j, end)) {
                    Some(j) => {
                        i = j + end.chars().count();
                        *state = State::Code;
                    }
                    None => i = chars.len(),
                }
                Token::Comment
            }
            State::String(k) => {
                let quote = lang.strings[k].0;
                while i < chars.len() && !at(i, quote) {
                    i += if chars[i] == '\\' { 2 } else { 1 };
                }
                if i < chars.len() {
                    i += quote.chars().count();
                    *state = State::Code;
                }
                i = i.min(chars.len());
                Token::String
            }
            State::Code => {
                if lang.line_comments.iter().any(|c| at(i, c)) {
                    i = chars.len();
                    Token::Comment
                } else if let Some((open, _)) = lang.block_comment.filter(|(open, _)| at(i, open)) {
                    i += open.chars().count();
                    *state = State::Comment;
                    Token::Comment
                } else if let Some(k) = lang.strings.iter().position(|(quote, _)| at(i, quote)) {
                    i += lang.strings[k].0.chars().count();
                    *state = State::String(k);
                    Token::String
                } else if chars[i].is_ascii_digit() && (i == 0 || !ident(chars[i - 1])) {
                    while i < chars.len() && (ident(chars[i]) || chars[i] == '.') {
                        i += 1;
                    }
                    Token::Number
                } else if ident(chars[i]) {
                    while i < chars.len() && ident(chars[i]) {
                        i += 1;
                    }
                    let word: String = chars[start..i].iter().collect();
                    let next = chars[i..].iter().find(|c| !c.is_whitespace());
                    let keyword = if lang.any_case { lang.keywords.contains(&word.to_ascii_lowercase().as_str()) } else { lang.keywords.contains(&word.as_str()) };
                    match () {
                        _ if keyword => Token::Keyword,
                        _ if next == Some(&'(') || (next == Some(&'!') && chars.get(i + 1) == Some(&'(')) => Token::Function,
                        _ if chars[start].is_uppercase() => Token::Type,
                        _ => Token::Plain,
                    }
                } else {
                    i += 1;
                    Token::Plain
                }
            }
        };
        tokens[start..i].fill(token);
    }
    // A string that can't run over lines ends with its line.
    if let State::String(k) = *state {
        if !lang.strings[k].1 {
            *state = State::Code;
        }
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each run of one token, as (text, token), leaving out plain text.
    fn runs(lang: &Lang, lines: &[&str]) -> Vec<(String, Token)> {
        let mut state = State::Code;
        let mut out: Vec<(String, Token)> = Vec::new();
        for text in lines {
            let tokens = line(lang, text, &mut state);
            let mut last = None;
            for (c, t) in text.chars().zip(tokens) {
                match out.last_mut() {
                    Some((s, prev)) if last == Some(t) && *prev == t => s.push(c),
                    _ => out.push((c.to_string(), t)),
                }
                last = Some(t);
            }
            out.push((String::new(), Token::Plain));
        }
        out.retain(|(s, t)| *t != Token::Plain && !s.trim().is_empty());
        out
    }

    use Token as T;

    #[test]
    fn rust_words_strings_numbers_and_comments() {
        let got = runs(&RUST, &[r#"pub fn go(x: Vec<u8>) -> String { println!("a \"b\"", 42); } // done"#]);
        let want = [
            ("pub", T::Keyword),
            ("fn", T::Keyword),
            ("go", T::Function),
            ("Vec", T::Type),
            ("String", T::Type),
            ("println", T::Function),
            (r#""a \"b\"""#, T::String),
            ("42", T::Number),
            ("// done", T::Comment),
        ];
        assert_eq!(got, want.map(|(s, t)| (s.to_string(), t)));
    }

    #[test]
    fn block_comments_and_long_strings_run_over_lines() {
        let got = runs(&GO, &["x /* one", "two */ y"]);
        assert_eq!(got, [("/* one".to_string(), T::Comment), ("two */".to_string(), T::Comment)]);
        let got = runs(&PYTHON, &["s = \"\"\"doc", "more\"\"\" if"]);
        assert_eq!(got, [("\"\"\"doc".to_string(), T::String), ("more\"\"\"".to_string(), T::String), ("if".to_string(), T::Keyword)]);
    }

    #[test]
    fn short_strings_end_with_their_line() {
        let got = runs(&PYTHON, &["x = 'oops", "def f():"]);
        assert_eq!(got, [("'oops".to_string(), T::String), ("def".to_string(), T::Keyword), ("f".to_string(), T::Function)]);
    }

    #[test]
    fn sql_keywords_match_any_case_and_languages_come_from_paths() {
        assert_eq!(runs(&SQL, &["SELECT a FROM t -- x"]), [("SELECT".into(), T::Keyword), ("FROM".into(), T::Keyword), ("-- x".into(), T::Comment)]);
        assert!(for_path("src/main.rs").is_some() && for_path("infra/main.tf").is_some() && for_path("README").is_none());
    }
}
