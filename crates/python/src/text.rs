//! Source text by position: what any parser of any language can compute the same way.

use crate::ast::{S, Stmt};
use sha2::{Digest, Sha256};

pub struct Text<'s> {
    pub source: &'s [u8],
    /// Byte spans of comments, in order.
    pub comments: Vec<(usize, usize)>,
}

impl Text<'_> {
    /// Where a statement starts, its decorators included.
    fn start(&self, s: &Stmt) -> usize {
        let first = match &s.kind {
            S::FunctionDef(d) => d.decorators.first(),
            S::ClassDef(c) => c.decorators.first(),
            _ => None,
        };
        match first {
            Some(d) => self.source[..d.pos.start]
                .iter()
                .rposition(|&c| c == b'@')
                .unwrap_or(d.pos.start),
            None => s.pos.start,
        }
    }

    /// A body's text without comments, every run of whitespace one space, hashed.
    pub fn digest(&self, body: &[Stmt]) -> String {
        let mut text = vec![];
        if let (Some(first), Some(last)) = (body.first(), body.last()) {
            let (start, end) = (self.start(first), last.pos.end);
            let mut at = start;
            // Comments are in order: those starting in [start, end).
            let first = self.comments.partition_point(|(a, _)| *a < start);
            let inside = self.comments[first..].iter().take_while(|(a, _)| *a < end);
            for &(a, b) in inside {
                text.extend_from_slice(&self.source[at..a]);
                at = b.min(end).max(at);
            }
            text.extend_from_slice(&self.source[at.min(end)..end]);
        }
        let mut joined = Vec::with_capacity(text.len());
        let mut i = 0;
        while i < text.len() {
            if text[i] == b'\\' && text.get(i + 1) == Some(&b'\n') {
                joined.push(b' ');
                i += 2;
            } else if text[i] == b'\\'
                && text.get(i + 1) == Some(&b'\r')
                && text.get(i + 2) == Some(&b'\n')
            {
                joined.push(b' ');
                i += 3;
            } else {
                joined.push(text[i]);
                i += 1;
            }
        }
        let words: Vec<&[u8]> = joined
            .split(|c| matches!(c, b' ' | b'\t' | b'\n' | b'\r' | b'\x0b' | b'\x0c'))
            .filter(|w| !w.is_empty())
            .collect();
        let hash = Sha256::digest(words.join(&b' '));
        hash.iter().take(8).map(|b| format!("{b:02x}")).collect()
    }
}
