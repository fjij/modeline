//! .gitattributes: which files are generated. Patterns work like gitignore and the last match wins.

use crate::owners::matches;

/// Whether `attributes`, a .gitattributes file's text, marks `path` as `linguist-generated`.
pub fn generated(attributes: &str, path: &str) -> bool {
    let mut marks = attributes.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        let pattern = words.next().filter(|p| !p.starts_with('#'))?;
        Some((pattern, words.filter_map(mark).next_back()?))
    });
    marks.rfind(|(pattern, _)| matches(pattern, path)).is_some_and(|(_, generated)| generated)
}

/// What one word of a line says about `linguist-generated`, if it's about that.
fn mark(word: &str) -> Option<bool> {
    match word {
        "linguist-generated" | "linguist-generated=true" => Some(true),
        "-linguist-generated" | "!linguist-generated" | "linguist-generated=false" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_matching_mark_wins() {
        let text = "# generated code\n*.pb.go linguist-generated=true\n/gen/** text linguist-generated\n/gen/keep.rs -linguist-generated\n*.lock linguist-generated=false\n*.rs diff=rust\n";
        assert!(generated(text, "api/v1/types.pb.go"));
        assert!(generated(text, "gen/a/b.rs"), "a line about another attribute changes nothing");
        assert!(!generated(text, "gen/keep.rs"), "unset by a later line");
        assert!(!generated(text, "Cargo.lock"));
        assert!(!generated(text, "src/main.rs"));
    }
}
