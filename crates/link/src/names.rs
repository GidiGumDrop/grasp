//! Quoting, and names split into words: rules cannot take strings apart, so names come
//! pre-split.

use crate::tables::{DIGIT, UNPRINTABLE};
use crate::{A, EmitFilter, FileIr, Id, Linker};
use rustc_hash::FxHashSet;
use std::fmt::Write;
use std::rc::Rc;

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

/// Whether quoting changes nothing but to add the quotes.
pub(crate) fn plain(s: &str) -> bool {
    s.bytes()
        .all(|b| (0x20..0x7f).contains(&b) && b != b'\\' && b != b'"')
}

pub fn q_into(out: &mut String, s: &str) {
    out.push('"');
    if plain(s) {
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

/// The words of a name that some rule can match, for `word` and for `last_word`.
pub(crate) struct Words {
    any: Vec<Id>,
    last: Option<Id>,
}

impl Linker {
    /// The facts of every name a file mentions or defines, skipping predicates outside `wanted`.
    pub(crate) fn name_facts(
        &mut self,
        ir: &FileIr,
        wanted: &FxHashSet<&str>,
        filter: EmitFilter,
        sink: &mut dyn FnMut(&'static str, &[A]),
    ) {
        if ir.error.is_some() {
            return;
        }
        if wanted.contains("mentioned") {
            for n in ir.mentioned.iter() {
                sink("mentioned", &[self.arg(n)]);
            }
        }
        let on = |p: &str| wanted.contains(p);
        let words = on("word") || on("last_word");
        if !words && !on("split") && !on("private") {
            return;
        }
        let mut all: Vec<Id> = ir.names.iter().collect();
        for d in &ir.defs {
            all.push(self.cut(d.sym).1);
        }
        // In an order that does not depend on which files came before.
        let mut seen = FxHashSet::default();
        all.retain(|&n| seen.insert(n));
        for n in all {
            if words {
                let ws = self.words(n, wanted, filter);
                for &w in &ws.any {
                    sink("word", &[self.arg(n), self.arg(w)]);
                }
                if let Some(last) = ws.last {
                    sink("last_word", &[self.arg(n), self.arg(last)]);
                }
            }
            let text = self.name(n);
            if on("split")
                && let Some((head, last)) = text.rsplit_once('_')
                && !head.is_empty()
            {
                sink("split", &[self.arg(n), A::Q(head), A::Q(last)]);
            }
            if on("private") && text.starts_with('_') && !text.ends_with("__") {
                sink("private", &[self.arg(n)]);
            }
        }
    }

    /// The words of a name that facts are wanted of, which many files can use. A linker is
    /// asked for the same facts of all its files.
    fn words(&mut self, n: Id, wanted: &FxHashSet<&str>, filter: EmitFilter) -> Rc<Words> {
        if let Some(ws) = self.words.get(&n) {
            return ws.clone();
        }
        let use_of = |pred: &str, w: &str| {
            wanted.contains(pred) && filter.may.is_none_or(|may| may(pred, 1, &A::Q(w)))
        };
        let all = words(self.name(n));
        let any = all.iter().filter(|w| use_of("word", w));
        let any = any.map(|w| self.sym(w)).collect();
        let last = all.last().filter(|w| use_of("last_word", w));
        let last = last.map(|w| self.sym(w));
        let ws = Rc::new(Words { any, last });
        self.words.insert(n, ws.clone());
        ws
    }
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
