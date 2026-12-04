//! CODEOWNERS: which files are yours. Patterns work like gitignore and the last match wins.

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pattern: String,
    owners: Vec<String>,
}

pub fn parse(text: &str) -> Vec<Rule> {
    text.lines()
        .filter_map(|line| {
            let line = line.split(" #").next()?.trim();
            let mut words = line.split_whitespace();
            let pattern = words.next().filter(|p| !p.starts_with('#'))?;
            Some(Rule { pattern: pattern.to_string(), owners: words.map(str::to_lowercase).collect() })
        })
        .collect()
}

/// The owners of `path`, as "@login" or "@org/slug": the last matching rule's.
fn owners<'r>(rules: &'r [Rule], path: &str) -> &'r [String] {
    rules.iter().rev().find(|r| matches(&r.pattern, path)).map_or(&[], |r| &r.owners)
}

/// Whether `owner` ("@name") is one of `names` (logins or "org/slug" teams).
fn named(owner: &str, names: &[String]) -> bool {
    names.iter().any(|n| owner.trim_start_matches('@').eq_ignore_ascii_case(n))
}

/// Whether the last rule matching `path` names you or one of your teams ("org/slug").
pub fn is_mine(rules: &[Rule], path: &str, login: &str, teams: &[String]) -> bool {
    owners(rules, path).iter().any(|o| named(o, &[login.to_string()]) || named(o, teams))
}

/// A group of code owners, one of whom has to approve some of a PR's files.
#[derive(Clone, Debug, PartialEq)]
pub struct Need {
    pub owners: Vec<String>,
    pub files: usize,
    pub approved: bool,
}

impl Need {
    /// Whether one of `names` (logins or "org/slug" teams) is in the group.
    pub fn includes(&self, names: &[String]) -> bool {
        self.owners.iter().any(|o| named(o, names))
    }
}

/// The code owners `paths` need approvals from, by group. `approvers` are logins and "org/slug" teams.
pub fn needs<'p>(rules: &[Rule], paths: impl IntoIterator<Item = &'p str>, approvers: &[String]) -> Vec<Need> {
    let mut needs: Vec<Need> = Vec::new();
    for path in paths {
        let owners = owners(rules, path);
        if owners.is_empty() {
            continue;
        }
        match needs.iter_mut().find(|n| n.owners == owners) {
            Some(need) => need.files += 1,
            None => needs.push(Need { owners: owners.to_vec(), files: 1, approved: owners.iter().any(|o| named(o, approvers)) }),
        }
    }
    needs
}

pub fn matches(pattern: &str, path: &str) -> bool {
    let dir_only = pattern.ends_with('/');
    let trimmed = pattern.trim_end_matches('/');
    // A pattern with a slash before its end is relative to the repo root; others match at any depth.
    let anchored = trimmed.contains('/');
    let mut pat: Vec<&str> = trimmed.trim_start_matches('/').split('/').collect();
    if !anchored {
        pat.insert(0, "**");
    }
    let segs: Vec<&str> = path.split('/').collect();
    // A pattern also matches everything inside a directory it matches, except that GitHub's
    // "docs/*" stops at one level.
    let nests = pat.last() != Some(&"*");
    let shortest = if nests { 1 } else { segs.len() };
    let longest = if dir_only { segs.len() - 1 } else { segs.len() };
    (shortest..=longest).any(|n| glob(&pat, &segs[..n]))
}

fn glob(pat: &[&str], segs: &[&str]) -> bool {
    match pat.split_first() {
        None => segs.is_empty(),
        Some((&"**", rest)) => (0..=segs.len()).any(|k| glob(rest, &segs[k..])),
        Some((p, rest)) => segs.split_first().is_some_and(|(s, more)| wildcard(p.as_bytes(), s.as_bytes()) && glob(rest, more)),
    }
}

/// `*` and `?` within one path segment.
fn wildcard(p: &[u8], s: &[u8]) -> bool {
    match (p.first(), s.first()) {
        (None, _) => s.is_empty(),
        (Some(b'*'), _) => wildcard(&p[1..], s) || (!s.is_empty() && wildcard(p, &s[1..])),
        (Some(b'?'), Some(_)) => wildcard(&p[1..], &s[1..]),
        (Some(a), Some(b)) => a == b && wildcard(&p[1..], &s[1..]),
        (Some(_), None) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_follow_github_rules() {
        assert!(matches("*.js", "src/app/x.js"));
        assert!(matches("/docs/", "docs/a/b.md"));
        assert!(!matches("/docs/", "src/docs/a.md"));
        assert!(matches("apps/", "x/apps/y.rs"));
        assert!(!matches("apps/", "x/apps"));
        assert!(matches("docs/*", "docs/a.md"));
        assert!(!matches("docs/*", "docs/a/b.md"));
        assert!(matches("/build/logs", "build/logs/x/y.log"));
        assert!(matches("**/logs", "a/b/logs/x"));
        assert!(matches("src/**/*.rs", "src/a/b/c.rs"));
        assert!(matches("src/**/*.rs", "src/c.rs"));
        assert!(matches("*", "anything/at/all"));
        assert!(!matches("/a?c", "abbc"));
    }

    #[test]
    fn last_match_wins_and_teams_count() {
        let rules = parse("# comment\n* @someone\n/data/ @acme/Platform # ours\n/data/vendor/\n");
        let teams = ["acme/platform".to_string()];
        assert!(is_mine(&rules, "data/x.py", "me", &teams));
        assert!(!is_mine(&rules, "data/vendor/x.py", "me", &teams), "unowned by a later rule");
        assert!(!is_mine(&rules, "other.py", "me", &teams));
        assert!(is_mine(&rules, "other.py", "SomeOne", &[]));
    }

    #[test]
    fn needs_group_files_by_owners() {
        let rules = parse("* @someone\n/data/ @o/data @bob\n/data/vendor/\n");
        let paths = ["a.py", "data/x.py", "data/y.py", "data/vendor/z.py"];
        let needs = needs(&rules, paths, &["o/Data".to_string()]);
        let want = [
            Need { owners: vec!["@someone".into()], files: 1, approved: false },
            Need { owners: vec!["@o/data".into(), "@bob".into()], files: 2, approved: true },
        ];
        assert_eq!(needs, want, "files with no owners need nobody");
        assert!(needs[1].includes(&["me".into(), "o/data".into()]));
        assert!(!needs[0].includes(&["me".into(), "o/data".into()]));
    }
}
