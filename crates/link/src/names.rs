//! Quoting, and names split into words: rules cannot take strings apart, so names come
//! pre-split.

use crate::tables::{DIGIT, UNPRINTABLE};
use crate::{A, Fact};
use grasp_ir::Ir;
use rustc_hash::FxHashSet;
use std::collections::BTreeSet;
use std::fmt::Write;

fn within(table: &[(u32, u32)], c: char) -> bool {
    let c = c as u32;
    let i = table.partition_point(|&(_, b)| b < c);
    table.get(i).is_some_and(|&(a, _)| a <= c)
}

fn printable(c: char) -> bool {
    !within(UNPRINTABLE, c)
}

fn digit(c: char) -> bool {
    within(DIGIT, c)
}

/// Quote for ASP. Source text is untrusted: a raw NUL would truncate the program in a C API and
/// silently drop every later fact, so it must never reach one.
pub fn q(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    q_into(&mut out, s);
    out
}

pub fn clean_str(s: &str) -> std::borrow::Cow<'_, str> {
    if s.bytes().all(|b| (0x20..0x7f).contains(&b) || b == b'\n') {
        return std::borrow::Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            ' '..='~' | '\n' => out.push(c),
            c if !c.is_ascii() && printable(c) => out.push(c),
            c => {
                let _ = write!(out, "<U+{:04X}>", c as u32);
            }
        }
    }
    std::borrow::Cow::Owned(out)
}

pub fn q_into(out: &mut String, s: &str) {
    out.push('"');
    if s.bytes()
        .all(|b| (0x20..0x7f).contains(&b) && b != b'\\' && b != b'"')
    {
        out.push_str(s);
    } else {
        for c in s.chars() {
            match c {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                '\n' => out.push_str("\\n"),
                ' '..='~' => out.push(c),
                c if !c.is_ascii() && printable(c) => out.push(c),
                c => {
                    let _ = write!(out, "<U+{:04X}>", c as u32);
                }
            }
        }
    }
    out.push('"');
}

/// What `[A-Z]+(?![a-z])|[A-Z]?[a-z]+|\d+` finds, lowercased.
fn words(n: &str) -> Vec<String> {
    let cs: Vec<char> = n.chars().collect();
    let (upper, lower) = (
        |c: char| c.is_ascii_uppercase(),
        |c: char| c.is_ascii_lowercase(),
    );
    let run = |i: usize, f: &dyn Fn(char) -> bool| cs[i..].iter().take_while(|&&c| f(c)).count();
    let (mut out, mut i) = (vec![], 0);
    while i < cs.len() {
        let k = run(i, &upper);
        let len = if k > 0 && !cs.get(i + k).is_some_and(|&c| lower(c)) {
            k
        } else if k >= 2 {
            k - 1
        } else if k == 1 && cs.get(i + 1).is_some_and(|&c| lower(c)) {
            1 + run(i + 1, &lower)
        } else if lower(cs[i]) {
            run(i, &lower)
        } else {
            run(i, &digit)
        };
        if len == 0 {
            i += 1;
            continue;
        }
        out.push(
            cs[i..i + len]
                .iter()
                .collect::<String>()
                .to_ascii_lowercase(),
        );
        i += len;
    }
    out
}

fn split_name_into(n: &str, wanted: &FxHashSet<&str>, sink: &mut dyn FnMut(&'static str, &[A])) {
    let want_word = wanted.contains("word");
    let want_last = wanted.contains("last_word");
    if want_word || want_last {
        let ws = words(n);
        if want_word {
            for x in &ws {
                sink("word", &[A::Q(n), A::Q(x)]);
            }
        }
        if want_last && let Some(last) = ws.last() {
            sink("last_word", &[A::Q(n), A::Q(last)]);
        }
    }
    if wanted.contains("split")
        && let Some((head, last)) = n.rsplit_once('_')
        && !head.is_empty()
    {
        sink("split", &[A::Q(n), A::Q(head), A::Q(last)]);
    }
    if wanted.contains("private") && n.starts_with('_') && !n.ends_with("__") {
        sink("private", &[A::Q(n)]);
    }
}

/// Stream name facts for one file directly to `sink`, skipping predicates outside `wanted`.
pub fn name_facts_into(
    ir: &Ir,
    wanted: &FxHashSet<&str>,
    sink: &mut dyn FnMut(&'static str, &[A]),
) {
    if ir.error.is_some() {
        return;
    }
    if wanted.contains("mentioned") {
        for n in &ir.mentioned {
            sink("mentioned", &[A::Q(n)]);
        }
    }
    if wanted.contains("word")
        || wanted.contains("last_word")
        || wanted.contains("split")
        || wanted.contains("private")
    {
        let defined = ir
            .defs
            .iter()
            .map(|d| d.sym.rsplit('.').next().unwrap_or(&d.sym));
        let all: BTreeSet<&str> = ir.names.iter().map(String::as_str).chain(defined).collect();
        for n in all {
            split_name_into(n, wanted, sink);
        }
    }
}

/// The facts of every name a file mentions or defines. The same name in two files gives the
/// same facts.
pub fn name_facts(ir: &Ir) -> FxHashSet<Fact> {
    let mut out = FxHashSet::default();
    let all: FxHashSet<&str> = ["mentioned", "word", "last_word", "split", "private"]
        .into_iter()
        .collect();
    name_facts_into(ir, &all, &mut |pred, args| {
        out.insert(Fact::new(pred, args));
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_split_as_the_regex_does() {
        let cases = [
            ("HTTPServer", vec!["http", "server"]),
            ("getHTTP2Response", vec!["get", "http", "2", "response"]),
            ("snake_case_x", vec!["snake", "case", "x"]),
            ("ABC", vec!["abc"]),
            ("A", vec!["a"]),
            ("aB", vec!["a", "b"]),
            ("_X1y", vec!["x", "1", "y"]),
            ("Ab", vec!["ab"]),
            ("ABc", vec!["a", "bc"]),
        ];
        for (n, want) in cases {
            assert_eq!(words(n), want, "{n}");
        }
    }

    #[test]
    fn quoting() {
        assert_eq!(q("a\"b\\c\nd"), "\"a\\\"b\\\\c\\nd\"");
        assert_eq!(q("a\0b"), "\"a<U+0000>b\"");
        assert_eq!(q("é"), "\"é\"");
    }
}
