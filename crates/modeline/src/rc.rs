//! A config file's machinery: a file of commands, one a line, that the apps read their own settings from. Pure.

/// What a part of a config's line is, for how to colour it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    Comment,
    Command,
    Keys,
    Title,
    Plain,
}

/// A line of a config in parts, each with what it is. Together the parts are the whole line. `titled` are
/// the commands that take a title first, like `section`.
pub fn paint<'l>(line: &'l str, titled: &[&str]) -> Vec<(Paint, &'l str)> {
    let body = line.trim_start();
    let indent = &line[..line.len() - body.len()];
    // A first word, and what follows it.
    fn split(text: &str) -> (&str, &str) {
        text.split_at(text.find(' ').unwrap_or(text.len()))
    }
    let (name, rest) = split(body);
    let space = &rest[..rest.len() - rest.trim_start().len()];
    let rest = rest.trim_start();
    let parts = match name {
        _ if body.starts_with('"') => vec![(Paint::Comment, body)],
        _ if body.starts_with('\\') => vec![(Paint::Command, &body[..1]), (Paint::Plain, &body[1..])],
        _ if titled.contains(&name) => {
            let end = rest.strip_prefix('"').and_then(|quoted| quoted.find('"')).map_or(split(rest).0.len(), |end| end + 2);
            vec![(Paint::Command, name), (Paint::Plain, space), (Paint::Title, &rest[..end]), (Paint::Plain, &rest[end..])]
        }
        _ if name.ends_with("map") => {
            let (keys, action) = split(rest);
            vec![(Paint::Command, name), (Paint::Plain, space), (Paint::Keys, keys), (Paint::Plain, action)]
        }
        _ => vec![(Paint::Command, name), (Paint::Plain, space), (Paint::Plain, rest)],
    };
    std::iter::once((Paint::Plain, indent)).chain(parts).filter(|(_, text)| !text.is_empty()).collect()
}

/// A command of a config and the lines it's on: its first, and the one after its last.
pub type Span = (usize, usize, String);

/// The config's commands, each with the lines it's on. Lines that start with `"` are comments, and ones that
/// start with `\` carry on the command before them, even past comments and gaps: those are then among the
/// command's lines.
pub fn spans(text: &str) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        match (line.strip_prefix('\\'), spans.last_mut()) {
            _ if line.is_empty() || line.starts_with('"') => {}
            (Some(more), Some((_, end, command))) => (*end, *command) = (n + 1, format!("{command} {}", more.trim())),
            _ => spans.push((n, n + 1, line.to_string())),
        }
    }
    spans
}

/// The config's commands, each with the number of the line it starts on.
pub fn commands(text: &str) -> Vec<(usize, String)> {
    spans(text).into_iter().map(|(start, _, command)| (start + 1, command)).collect()
}

/// What a command sets, so that a later one for the same thing takes its place: a `titled` one by its title, a
/// binding by its keys and modes, anything else by its name.
fn sets(command: &str, titled_names: &[&str]) -> String {
    let (name, rest) = command.split_once(' ').unwrap_or((command, ""));
    match name {
        _ if titled_names.contains(&name) => format!("{name} {}", titled(rest).map_or(rest, |(title, _)| title)),
        _ if name.ends_with("map") => format!("{} {}", name.replace("unmap", "map").replace("noremap", "map"), rest.split_whitespace().next().unwrap_or_default()),
        _ => name.to_string(),
    }
}

/// A title and what it's for, from what follows a command like `section`. A title of several words is in quotes.
pub fn titled(rest: &str) -> Option<(&str, &str)> {
    let rest = rest.trim();
    let (title, search) = match rest.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?,
        None => rest.split_once(' ')?,
    };
    Some((title.trim(), search.trim())).filter(|(title, search)| !title.is_empty() && !search.is_empty())
}

/// The config with `command` kept in it: in place of the command that set the same thing, or at the end.
pub fn keep(text: &str, command: &str, titled: &[&str]) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let all = spans(text);
    let same = all.iter().position(|(.., c)| sets(c, titled) == sets(command, titled));
    let Some(&(start, end, _)) = same.map(|at| &all[at]) else {
        return format!("{}\n{command}\n", text.trim_end());
    };
    let kept: Vec<&str> = lines[..start].iter().copied().chain([command]).chain(lines[end..].iter().copied()).collect();
    kept.join("\n") + "\n"
}

/// The config's lines put together again, with each of `spans` in turn replaced by what `with` says for it.
pub fn respun(text: &str, with: impl Fn(&Span, &[&str]) -> Vec<String>) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<String> = Vec::new();
    let mut at = 0;
    for span in spans(text) {
        out.extend(lines[at..span.0].iter().map(|line| line.to_string()));
        out.extend(with(&span, &lines[span.0..span.1]));
        at = span.1;
    }
    out.extend(lines[at..].iter().map(|line| line.to_string()));
    out.join("\n") + "\n"
}

/// The config with the `name` command titled `title` moved `by` places among the `name` commands: only
/// their lines change places, each with the lines that carry it on.
pub fn moved(text: &str, name: &str, title: &str, by: isize) -> String {
    let title_of = |command: &str| command.strip_prefix(name).and_then(titled).map(|(title, _)| title.to_string());
    let named: Vec<Span> = spans(text).into_iter().filter(|(.., command)| command.split(' ').next() == Some(name)).collect();
    let Some(from) = named.iter().position(|(.., command)| title_of(command).as_deref() == Some(title)) else { return text.to_string() };
    let to = (from as isize + by).clamp(0, named.len() as isize - 1) as usize;
    // The commands in their new order go into the places their lines are in now.
    let mut order: Vec<usize> = (0..named.len()).collect();
    let one = order.remove(from);
    order.insert(to, one);
    let lines: Vec<&str> = text.lines().collect();
    respun(text, |span, own| match named.iter().position(|one| one.0 == span.0) {
        Some(place) => lines[named[order[place]].0..named[order[place]].1].iter().map(|line| line.to_string()).collect(),
        None => own.iter().map(|line| line.to_string()).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_on_its_line_and_the_ones_that_carry_it_on() {
        let text = "\" views\nview A x = 1\n\n\" more of it\n  \\ AND y = 2\nkeys vim\n";
        assert_eq!(spans(text), [(1, 5, "view A x = 1 AND y = 2".to_string()), (5, 6, "keys vim".to_string())]);
        assert_eq!(commands(text), [(2, "view A x = 1 AND y = 2".to_string()), (6, "keys vim".to_string())]);
        assert_eq!(keep(text, "view A z = 3", &["view"]), "\" views\nview A z = 3\nkeys vim\n", "a replaced command leaves no line of it behind");
        assert_eq!(keep(text, "keys standard", &["view"]), text.replace("keys vim", "keys standard"));
        let two = "section \"My PRs\" is:pr\n\" mine\nkeys vim\nsection Other is:open\n";
        assert_eq!(moved(two, "section", "My PRs", 1), "section Other is:open\n\" mine\nkeys vim\nsection \"My PRs\" is:pr\n");
        assert_eq!((moved(two, "section", "Other", 5), moved(two, "section", "None", 1)), (two.to_string(), two.to_string()));
    }
}
