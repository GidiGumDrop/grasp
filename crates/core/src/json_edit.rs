//! Adds to a JSON file that people write too: every line that has nothing to do with it stays as it
//! is.

use crate::json_parse::{Value, parse, span, spans};

/// How a file is laid out: what one level is indented by, and how its lines end.
struct Layout<'t> {
    unit: &'t str,
    newline: &'static str,
}

/// The white space that the line at byte `at` begins with.
fn indent(text: &str, at: usize) -> &str {
    let line = &text[text[..at].rfind('\n').map_or(0, |i| i + 1)..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

impl Layout<'_> {
    fn of(text: &str) -> Layout<'_> {
        let mut indents = text.lines().map(|l| indent(l, 0));
        Layout {
            unit: indents.find(|i| !i.is_empty()).unwrap_or("  "),
            newline: if text.contains("\r\n") { "\r\n" } else { "\n" },
        }
    }

    /// `text`, laid out two spaces deep, as it is where lines begin with `start`.
    fn fit(&self, text: &str, start: &str) -> String {
        let line = |l: &str| {
            let rest = l.trim_start_matches(' ');
            self.unit.repeat((l.len() - rest.len()) / 2) + rest
        };
        let lines: Vec<String> = text.split('\n').map(line).collect();
        lines.join(&format!("{}{start}", self.newline))
    }
}

/// `text` with `items` at the end of the list or object whose brackets are at `start` and before
/// `end`.
fn append(text: &str, (start, end): (usize, usize), items: &[Item]) -> String {
    let layout = Layout::of(text);
    let inner = &text[start + 1..end - 1];
    let filled = inner.trim_end();
    let last = start + 1 + filled.len();
    if !filled.is_empty() && !inner.contains('\n') {
        let new: String = items.iter().map(|i| format!(", {}", i.inline())).collect();
        return format!("{}{new}{}", &text[..last], &text[last..]);
    }
    let outer = indent(text, if filled.is_empty() { start } else { end - 1 });
    // Beside what is there, if that begins a line.
    let first = start + 1 + (inner.len() - inner.trim_start().len());
    let beside = !filled.is_empty() && text[start..first].contains('\n');
    let own = match beside {
        true => indent(text, first).to_string(),
        false => format!("{outer}{}", layout.unit),
    };
    let new: Vec<String> = items
        .iter()
        .map(|i| layout.fit(&i.pretty(), &own))
        .collect();
    let nl = layout.newline;
    let new = new.join(&format!(",{nl}{own}"));
    match filled.is_empty() {
        true => format!(
            "{}{nl}{own}{new}{nl}{outer}{}",
            &text[..=start],
            &text[end - 1..]
        ),
        false => format!("{},{nl}{own}{new}{}", &text[..last], &text[last..]),
    }
}

/// What a list or an object is made of.
enum Item {
    Of(Value),
    Entry(String, Value),
}

impl Item {
    fn written(&self, how: fn(&Value) -> String) -> String {
        match self {
            Item::Of(v) => how(v),
            Item::Entry(k, v) => format!("{}: {}", Value::Str(k.clone()).pretty(), how(v)),
        }
    }

    fn pretty(&self) -> String {
        self.written(Value::pretty)
    }

    fn inline(&self) -> String {
        self.written(Value::inline)
    }
}

/// `text` with `new` at the end of the list that the keys in `path` lead to. What is missing on
/// the way there is added. None when `text` is not JSON, or has something else in that place.
pub fn add(text: &str, path: &[&str], new: Vec<Value>) -> Option<String> {
    let there = |n: usize| span(text, &path[..n]);
    let deep = (0..=path.len()).rev().find(|&n| there(n).is_some())?;
    let at = there(deep)?;
    let (kind, items) = match path[deep..].split_first() {
        None => ('[', new.into_iter().map(Item::Of).collect()),
        Some((key, below)) => {
            let nest = |v, k: &&str| Value::Obj(vec![(k.to_string(), v)]);
            let value = below.iter().rev().fold(Value::Arr(new), nest);
            ('{', vec![Item::Entry(key.to_string(), value)])
        }
    };
    text[at.0..]
        .starts_with(kind)
        .then(|| append(text, at, &items))
}

/// `text` with `"key": value` added to the object that `path` leads to. What is missing on the
/// way there is added. None when `text` is not JSON, or has something else in that place.
pub fn set(text: &str, path: &[&str], key: &str, value: Value) -> Option<String> {
    let there = |n: usize| span(text, &path[..n]);
    let deep = (0..=path.len()).rev().find(|&n| there(n).is_some())?;
    let at = there(deep)?;
    let items = match path[deep..].split_first() {
        None => vec![Item::Entry(key.to_string(), value)],
        Some((next, below)) => {
            let leaf = Value::Obj(vec![(key.to_string(), value)]);
            let nest = |v, k: &&str| Value::Obj(vec![(k.to_string(), v)]);
            let nested = below.iter().rev().fold(leaf, nest);
            vec![Item::Entry(next.to_string(), nested)]
        }
    };
    text[at.0..]
        .starts_with('{')
        .then(|| append(text, at, &items))
}

/// `text` with `new` wherever `path` leads to the text `old`. In `path`, `*` is every item of a list.
pub fn replace(text: &str, path: &[&str], old: &str, new: &str) -> String {
    let mut out = text.to_string();
    // From the end, as what is before a change stays in its place.
    for (start, end) in spans(text, path).into_iter().rev() {
        if parse(&text[start..end]).is_ok_and(|v| v.as_str() == Some(old)) {
            out.replace_range(start..end, &Value::Str(new.into()).pretty());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(text: &str, path: &[&str], new: &str) -> Option<String> {
        add(text, path, vec![parse(new).unwrap()])
    }

    #[test]
    fn what_is_there_stays_as_it_is_written() {
        let old = "{\n    \"on\": [\"x\"],  \n    \"a\": {\"b\": []},\n\n    \"n\": 1.50\n}\n";
        assert_eq!(
            put(old, &["on"], "\"y\"").unwrap(),
            old.replace("[\"x\"]", "[\"x\", \"y\"]")
        );
        assert_eq!(
            put(old, &["a", "c"], "{\"d\": 1}").unwrap(),
            old.replace("[]}", "[], \"c\": [{\"d\": 1}]}")
        );
        assert_eq!(
            put(old, &["new", "deny"], "2").unwrap(),
            old.replace(
                "1.50\n",
                "1.50,\n    \"new\": {\n        \"deny\": [\n            2\n        ]\n    }\n"
            )
        );
        assert_eq!(
            put(old, &["a", "b"], "2").unwrap(),
            old.replace("[]", "[\n        2\n    ]")
        );
    }

    #[test]
    fn it_is_added_as_the_file_is_laid_out() {
        let tabs = "{\r\n\t\"a\": [\r\n\t\t1\r\n\t]\r\n}";
        assert_eq!(
            put(tabs, &["a"], "{\"b\": 2}").unwrap(),
            "{\r\n\t\"a\": [\r\n\t\t1,\r\n\t\t{\r\n\t\t\t\"b\": 2\r\n\t\t}\r\n\t]\r\n}"
        );
        assert_eq!(
            put("{}", &["a"], "1").unwrap(),
            "{\n  \"a\": [\n    1\n  ]\n}"
        );
        // Of two entries with one name, the last counts.
        assert_eq!(
            put("{\"a\": [], \"a\": [1]}", &["a"], "2").unwrap(),
            "{\"a\": [], \"a\": [1, 2]}"
        );
        // A bracket in a text is none.
        assert_eq!(
            put("{\"]\": \"}\", \"\\u0061\": [\"]\"]}", &["a"], "2").unwrap(),
            "{\"]\": \"}\", \"\\u0061\": [\"]\", 2]}"
        );
    }

    #[test]
    fn it_is_not_added_to_something_else() {
        for text in ["", "[1]", "{\"a\": 1}", "{\"a\": {}}", "// a\n{}", "{} {}"] {
            assert_eq!(put(text, &["a"], "1"), None, "{text}");
        }
        assert_eq!(put("{\"a\": [1]}", &["a", "b"], "1"), None);
    }

    #[test]
    fn a_text_is_replaced_only_where_the_path_leads() {
        let put = |text: &str| replace(text, &["a", "*", "b"], "old", "a longer one");
        let text = r#"{"b": "old", "a": [{"b": "old"}, "old", {"c": "old"}, {"b":"\u006fld"}, {"b": "older"}]}"#;
        assert_eq!(
            put(text),
            r#"{"b": "old", "a": [{"b": "a longer one"}, "old", {"c": "old"}, {"b":"a longer one"}, {"b": "older"}]}"#
        );
        // What is not JSON stays as it is.
        let commented = "{\n  // \"b\": \"old\"\n  \"a\": [{\"b\": \"old\"}]\n}\n";
        assert_eq!(put(commented), commented);
    }

    #[test]
    fn entries_are_added_to_objects_without_rewriting_them() {
        let server = parse(r#"{"command": "grasp", "args": ["mcp"]}"#).unwrap();
        let added = set("{}\n", &["mcpServers"], "grasp", server.clone()).unwrap();
        let parsed = parse(&added).unwrap();
        let grasp = parsed.get("mcpServers").and_then(|m| m.get("grasp"));
        assert_eq!(
            grasp.and_then(|g| g.get("command")).and_then(Value::as_str),
            Some("grasp")
        );
        let existing = "{\n    \"mcpServers\": {\n        \"other\": {\"command\": \"x\"}\n    },\n    \"n\": 1.50\n}\n";
        let merged = set(existing, &["mcpServers"], "grasp", server.clone()).unwrap();
        assert!(merged.contains("\"other\": {\"command\": \"x\"}"));
        assert!(merged.contains("\"n\": 1.50"));
        assert!(merged.contains("\"grasp\": {"));
        assert_eq!(
            set("{\"mcpServers\": 1}", &["mcpServers"], "grasp", server),
            None
        );
    }
}
