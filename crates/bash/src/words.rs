//! What the text of a word comes to.

use crate::parse::{Kind, Node};

/// `raw` as the shell sees it once quotes and backslashes are gone.
pub fn unquote(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    let mut quote = None;
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, '\'' | '"') => quote = Some(c),
            (Some(q), c) if q == c => quote = None,
            (None, '\\') => {
                // A backslash at the end of a line joins it with the next.
                out.extend(chars.next().filter(|c| *c != '\n'));
            }
            (Some('"'), '\\') => match chars.peek() {
                Some('\n') => drop(chars.next()),
                Some('$' | '`' | '"' | '\\') => out.extend(chars.next()),
                _ => out.push(c),
            },
            _ => out.push(c),
        }
    }
    out
}

/// What `$'..'` comes to, for the escapes that are common.
pub fn unescape(raw: &str) -> String {
    let inside = raw.strip_prefix("$'").and_then(|r| r.strip_suffix('\''));
    let mut chars = inside.unwrap_or(raw).chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('e' | 'E') => out.push('\u{1b}'),
            Some(c @ ('\\' | '\'' | '"' | '?')) => out.push(c),
            // Codes of characters stay as they are written.
            Some(c) => out.extend(['\\', c]),
            None => {}
        }
    }
    out
}

/// The text of a word, or of a part of one, when nothing in it is expanded.
pub fn literal(n: Node) -> Option<String> {
    match n.kind() {
        Kind::Plain | Kind::Single | Kind::Operator => Some(unquote(n.text())),
        Kind::Escaped => Some(unescape(n.text())),
        // What is in quotes is escaped by its own rules.
        Kind::Double => {
            let plain = n.children().all(|p| p.kind() == Kind::Plain);
            plain.then(|| unquote(n.text().trim_start_matches('$')))
        }
        Kind::Word => n.children().map(literal).collect(),
        Kind::Assign => {
            let plain = n
                .children()
                .all(|p| p.kind() == Kind::Name || literal(p).is_some());
            plain.then(|| unquote(n.text()))
        }
        // `*.@(a|b)` is a pattern, but nothing in it is expanded.
        Kind::Other => {
            let inside: Option<String> = n.children().map(literal).collect();
            inside.map(|_| n.text().to_string())
        }
        _ => None,
    }
}

fn is_name(c: char) -> bool {
    c == '_' || c.is_ascii_alphanumeric()
}

/// The names that arithmetic such as `i = 1, j++` sets.
pub fn set_by_arithmetic(text: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut at = 0;
    while let Some(from) = text[at..].find(is_name).map(|i| at + i) {
        let len = text[from..].find(|c| !is_name(c));
        let end = len.map_or(text.len(), |n| from + n);
        at = end;
        let (before, after) = (text[..from].trim_end(), text[end..].trim_start());
        let steps = |s: &str| s.starts_with("++") || s.starts_with("--");
        let op = after.trim_start_matches(['+', '-', '*', '/', '%', '&', '|', '^']);
        let sets = op.starts_with('=') && !op.starts_with("==") && after.len() - op.len() < 2
            || steps(after)
            || before.ends_with("++")
            || before.ends_with("--");
        let named = text[from..].starts_with(|c: char| !c.is_ascii_digit());
        if sets && named && !before.ends_with(['$', '{']) {
            out.push(&text[from..end]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_go_as_the_shell_takes_them() {
        for (raw, want) in [
            (r#"a'b c'"d""#, "ab cd"),
            (r#""a\"b\n\$x""#, "a\"b\\n$x"),
            (r"a\ b\\", r"a b\"),
            ("a\\\nb", "ab"),
            (r"'a\b'", r"a\b"),
        ] {
            assert_eq!(unquote(raw), want, "{raw}");
        }
        assert_eq!(unescape(r"$'a\n\'\x41'"), "a\n'\\x41");
    }

    #[test]
    fn arithmetic_sets_names() {
        assert_eq!(
            set_by_arithmetic("((i=0, j += 2; k==1; m++))"),
            ["i", "j", "m"]
        );
        assert_eq!(set_by_arithmetic("a <= b && --c || d != 1"), ["c"]);
        assert!(set_by_arithmetic("x << 2").is_empty());
    }
}
