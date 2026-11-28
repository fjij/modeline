//! The file tree beside a PR's diff: its changed files under their folders. Pure.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    /// A folder, by its path from the repo root. Folders holding only one folder show as one, like "src/app".
    Dir { path: String, name: String, depth: usize },
    /// A changed file, by its index in the PR's files. `was` marks where a moved file used to be.
    File { file: usize, name: String, depth: usize, was: bool },
}

impl Node {
    pub fn depth(&self) -> usize {
        match self {
            Node::Dir { depth, .. } | Node::File { depth, .. } => *depth,
        }
    }
}

/// The order the tree shows two paths in: folders before files, each by name. The diff lists files this way too.
pub fn order(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.split('/').peekable(), b.split('/').peekable());
    loop {
        let (Some(x), Some(y)) = (a.next(), b.next()) else { return Ordering::Equal };
        // A part with more after it is a folder.
        let by_kind = b.peek().is_some().cmp(&a.peek().is_some());
        match by_kind.then(x.cmp(y)) {
            Ordering::Equal => {}
            other => return other,
        }
    }
}

#[derive(Default)]
struct Dir<'a> {
    dirs: BTreeMap<&'a str, Dir<'a>>,
    files: Vec<(usize, &'a str, bool)>,
}

/// The tree of `files` (index, path, and whether it's where a moved file used to be), folders first, leaving
/// out what's inside `collapsed` folders.
pub fn nodes<'a>(files: impl IntoIterator<Item = (usize, &'a str, bool)>, collapsed: &BTreeSet<String>) -> Vec<Node> {
    let mut root = Dir::default();
    for (i, path, was) in files {
        let mut parts: Vec<&str> = path.split('/').collect();
        let name = parts.pop().unwrap_or(path);
        let dir = parts.into_iter().fold(&mut root, |dir, part| dir.dirs.entry(part).or_default());
        dir.files.push((i, name, was));
    }
    let mut out = Vec::new();
    emit(&root, "", 0, collapsed, &mut out);
    out
}

fn emit(dir: &Dir, prefix: &str, depth: usize, collapsed: &BTreeSet<String>, out: &mut Vec<Node>) {
    for (&first, mut sub) in &dir.dirs {
        let mut name = first.to_string();
        while sub.files.is_empty() && sub.dirs.len() == 1 {
            let (&next, only) = sub.dirs.iter().next().unwrap();
            name = format!("{name}/{next}");
            sub = only;
        }
        let path = format!("{prefix}{name}");
        out.push(Node::Dir { path: path.clone(), name, depth });
        if !collapsed.contains(&path) {
            emit(sub, &format!("{path}/"), depth + 1, collapsed, out);
        }
    }
    out.extend(dir.files.iter().map(|&(file, name, was)| Node::File { file, name: name.to_string(), depth, was }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_sort_into_the_order_the_tree_shows() {
        let mut paths = ["README.md", "src/main.rs", "src/app/lib.rs", "a.rs", "src/x/y/z.rs", "docs/b.md"];
        paths.sort_by(|a, b| order(a, b));
        assert_eq!(paths, ["docs/b.md", "src/app/lib.rs", "src/x/y/z.rs", "src/main.rs", "README.md", "a.rs"]);
        let shown: Vec<usize> = nodes(paths.iter().enumerate().map(|(i, p)| (i, *p, false)), &BTreeSet::new())
            .iter()
            .filter_map(|n| match n {
                Node::File { file, .. } => Some(*file),
                Node::Dir { .. } => None,
            })
            .collect();
        assert_eq!(shown, [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn folders_first_with_lone_folders_joined() {
        let files = [(0, "README.md", false), (1, "src/app/main.rs", false), (2, "src/app/lib.rs", false), (3, "src/x/y/z.rs", false)];
        let shown: Vec<String> = nodes(files, &BTreeSet::new())
            .iter()
            .map(|n| match n {
                Node::Dir { name, depth, .. } => format!("{}{name}/", "  ".repeat(*depth)),
                Node::File { name, depth, .. } => format!("{}{name}", "  ".repeat(*depth)),
            })
            .collect();
        assert_eq!(shown, ["src/", "  app/", "    main.rs", "    lib.rs", "  x/y/", "    z.rs", "README.md"]);
        let closed = nodes(files, &BTreeSet::from(["src/app".to_string()]));
        assert_eq!(closed.len(), 5, "a collapsed folder hides its files");
    }
}
