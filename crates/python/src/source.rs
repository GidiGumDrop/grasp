//! A file's text, by position: lines, call sites, and what a literal says.

use crate::strings;
use grasp_ir::PyStr;
use grasp_syntax::Nested;
use ruff_python_ast::{Expr, ExprNumberLiteral, ExprStringLiteral, Number, Stmt, StringLiteral};
use ruff_text_size::{Ranged, TextRange, TextSize};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::cell::Cell;

pub struct Source<'s> {
    pub text: Cow<'s, str>,
    /// Where each line starts.
    lines: Vec<u32>,
    /// The line last asked for: the next one is usually near it.
    near: Cell<usize>,
    /// Calls by start and end; none in a string annotation, which is not part of the file.
    calls: Vec<TextRange>,
    /// How deep `conv` is in an expression.
    pub nested: Nested,
}

impl<'s> Source<'s> {
    pub fn new(text: Cow<'s, str>, calls: Vec<TextRange>) -> Source<'s> {
        let mut lines = vec![0];
        lines.extend(memchr::memchr_iter(b'\n', text.as_bytes()).map(|i| i as u32 + 1));
        Source {
            text,
            lines,
            near: Cell::new(0),
            calls,
            nested: Nested::default(),
        }
    }

    pub fn at(&self, r: impl Ranged) -> &str {
        &self.text[r.range()]
    }

    /// The line `at` is on, from 1.
    pub fn line(&self, at: TextSize) -> u32 {
        let (at, near) = (at.to_u32(), self.near.get());
        let on = |i: usize| self.lines[i] <= at && self.lines.get(i + 1).is_none_or(|&n| at < n);
        let i = match near {
            i if on(i) => i,
            i if i + 1 < self.lines.len() && on(i + 1) => i + 1,
            _ => self.lines.partition_point(|&s| s <= at) - 1,
        };
        self.near.set(i);
        i as u32 + 1
    }

    /// A call's number in its file, from 1. Calls in string annotations are 0.
    pub fn site(&self, call: TextRange) -> u32 {
        let key = (call.start(), call.end());
        let found = self
            .calls
            .binary_search_by_key(&key, |r| (r.start(), r.end()));
        found.map_or(0, |i| i as u32 + 1)
    }

    /// Where a definition's `def`, `async` or `class` is: after its decorators.
    pub fn defined(&self, s: &Stmt) -> TextSize {
        let decorators = match s {
            Stmt::FunctionDef(d) => &d.decorator_list,
            Stmt::ClassDef(c) => &c.decorator_list,
            _ => return s.start(),
        };
        let Some(last) = decorators.last() else {
            return s.start();
        };
        let bytes = self.text.as_bytes();
        let mut i = last.end().to_usize();
        while let Some(c) = bytes.get(i) {
            match c {
                b'#' => i = memchr::memchr(b'\n', &bytes[i..]).map_or(bytes.len(), |n| i + n),
                b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' | b'\\' => i += 1,
                _ => break,
            }
        }
        TextSize::new(i as u32)
    }

    /// A string's value as CPython has it: ruff's, unless it holds a surrogate.
    pub fn string(&self, s: &ExprStringLiteral) -> PyStr {
        let value = s.value.to_str();
        if !value.contains('\u{FFFD}') {
            return value.into();
        }
        let mut out = PyStr::new();
        for part in s.value.iter() {
            out.push_py(&self.part(part));
        }
        out
    }

    fn part(&self, s: &StringLiteral) -> PyStr {
        if s.flags.prefix().is_raw() {
            return (&*s.value).into();
        }
        strings::unescape(self.at(s.content_range())).unwrap_or_else(|| (&*s.value).into())
    }

    /// An integer, or None for a float or complex number.
    pub fn integer(&self, n: &ExprNumberLiteral) -> Option<grasp_ir::Expr> {
        let Number::Int(i) = &n.value else {
            return None;
        };
        Some(match i.as_i64() {
            Some(v) => grasp_ir::Expr::Int(v.into()),
            None => strings::integer(self.at(n)),
        })
    }

    /// A body's text without comments, every run of whitespace one space, hashed.
    pub fn digest(&self, body: &[Stmt], comments: &[TextRange]) -> String {
        let (Some(first), Some(last)) = (body.first(), body.last()) else {
            return grasp_syntax::hex8(&Sha256::digest(b""));
        };
        let (start, end) = (first.start(), last.end());
        let inside = &comments[comments.partition_point(|c| c.start() < start)..];
        let mut hash = Sha256::new();
        let (mut at, mut words) = (start, 0usize);
        // A word may go on after a comment only through a gap, so pieces are joined first.
        let mut text = Vec::with_capacity((end - start).to_usize());
        for c in inside.iter().take_while(|c| c.start() < end) {
            text.extend_from_slice(&self.text.as_bytes()[at.to_usize()..c.start().to_usize()]);
            at = c.end().min(end).max(at);
        }
        text.extend_from_slice(&self.text.as_bytes()[at.to_usize()..end.to_usize()]);
        for word in spaced(&mut text).split(|c| c.is_ascii_whitespace() || *c == b'\x0b') {
            if !word.is_empty() {
                if words > 0 {
                    hash.update(b" ");
                }
                hash.update(word);
                words += 1;
            }
        }
        grasp_syntax::hex8(&hash.finalize())
    }
}

/// `text` with each backslash that continues a line made a space.
fn spaced(text: &mut [u8]) -> &[u8] {
    for i in 0..text.len() {
        let continues = matches!(text[i + 1..], [b'\n', ..] | [b'\r', b'\n', ..]);
        if text[i] == b'\\' && continues {
            text[i] = b' ';
        }
    }
    text
}

/// The name a decorator, callee or base ends in: `c` of `a.b.c`.
pub fn last_name(e: &Expr) -> &str {
    match e {
        Expr::Attribute(a) => &a.attr,
        Expr::Name(n) => &n.id,
        _ => "",
    }
}
