//! Blanks, line breaks with the heredocs they begin, and looking ahead in plain text.

use super::{Kind, Parsed, Parser, Pending, Stuck};

/// What ends a word when it is not quoted.
pub(super) fn is_meta(c: u8) -> bool {
    matches!(
        c,
        b' ' | b'\t' | b'\n' | b';' | b'&' | b'|' | b'<' | b'>' | b'(' | b')'
    )
}

pub(super) fn starts_name(c: u8) -> bool {
    c == b'_' || c.is_ascii_alphabetic()
}

pub(super) fn in_name(c: u8) -> bool {
    c == b'_' || c.is_ascii_alphanumeric()
}

impl Parser<'_> {
    /// Goes past blanks, continued lines and a comment, where a word may begin.
    pub(super) fn blanks(&mut self) {
        loop {
            match self.at(0) {
                b' ' | b'\t' => self.pos += 1,
                b'\r' if self.at(1) == b'\n' => self.pos += 1,
                b'\\' if self.at(1) == b'\n' => self.pos += 2,
                b'\\' if self.at(1) == b'\r' && self.at(2) == b'\n' => self.pos += 3,
                b'#' => {
                    let start = self.pos;
                    while !self.done() && self.at(0) != b'\n' {
                        self.pos += 1;
                    }
                    self.comments.push((start as u32, self.pos as u32));
                }
                _ => return,
            }
        }
    }

    /// Goes past a line break, and past the heredocs that begin there.
    pub(super) fn line_break(&mut self) -> Parsed {
        self.pos += 1;
        std::mem::take(&mut self.heredocs)
            .iter()
            .try_for_each(|h| self.heredoc(h))
    }

    /// Goes past blanks and any line breaks.
    pub(super) fn lines(&mut self) -> Parsed {
        loop {
            self.blanks();
            if self.at(0) != b'\n' || self.done() {
                return Ok(());
            }
            self.line_break()?;
        }
    }

    fn heredoc(&mut self, h: &Pending) -> Parsed {
        let start = self.pos;
        let (mut body, mut next) = (self.end, self.end);
        let mut line = start;
        while line < self.end {
            let rest = &self.src[line..self.end];
            let len = rest.iter().position(|&c| c == b'\n').unwrap_or(rest.len());
            let mut text = &rest[..len];
            while h.tabs && text.first() == Some(&b'\t') {
                text = &text[1..];
            }
            let whole = text.strip_suffix(b"\r").unwrap_or(text) == h.ends.as_bytes();
            // `$(cat <<X` may end with `X)`.
            let closed = || {
                let after = text.strip_prefix(h.ends.as_bytes());
                self.substitutions > 0 && after.is_some_and(|t| t.first() == Some(&b')'))
            };
            if whole {
                (body, next) = (line, (line + len + 1).min(self.end));
                break;
            }
            if closed() {
                (body, next) = (line, line + (len - text.len()) + h.ends.len());
                break;
            }
            line += len + 1;
        }
        let mark = self.out.mark();
        if !h.literal {
            self.within(start, body, |p| p.quoted(None))?;
        }
        self.pos = body;
        self.close(Kind::Heredoc, mark, start);
        self.pos = next;
        Ok(())
    }

    /// The word that begins here, when no part of it is quoted or expanded.
    pub(super) fn bare(&self) -> &[u8] {
        let rest = &self.src[self.pos..self.end];
        let len = rest.iter().position(|&c| is_meta(c) || c == b'\r');
        &rest[..len.unwrap_or(rest.len())]
    }

    /// How long the name is that begins `ahead` of here.
    pub(super) fn name_len(&self, ahead: usize) -> usize {
        let rest = &self.src[(self.pos + ahead).min(self.end)..self.end];
        match rest.first() {
            Some(&c) if starts_name(c) => {
                let len = rest.iter().position(|&c| !in_name(c));
                len.unwrap_or(rest.len())
            }
            _ => 0,
        }
    }

    /// Where the bracket that opens at `from` is closed. Quotes and `$(..)` in it hide theirs.
    pub(super) fn closing(&self, from: usize, open: u8, close: u8) -> Option<usize> {
        let (mut i, mut depth) = (from, 0usize);
        while i < self.end {
            let c = self.src[i];
            match c {
                b'\\' => i += 1,
                b'\'' | b'"' => i = self.quote_end(i)?,
                _ if c == open => depth += 1,
                _ if c == close => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ => {}
            }
            i += 1;
        }
        None
    }

    /// Where the quote that opens at `from` is closed.
    fn quote_end(&self, from: usize) -> Option<usize> {
        let quote = self.src[from];
        let mut i = from + 1;
        while i < self.end {
            match self.src[i] {
                b'\\' if quote == b'"' => i += 1,
                c if c == quote => return Some(i),
                _ => {}
            }
            i += 1;
        }
        None
    }

    /// Where the `))` is that ends arithmetic begun just before here, if that is what it is: in
    /// `((a); (b))` the first brackets hold commands.
    pub(super) fn arithmetic_end(&self, from: usize) -> Option<usize> {
        // As if one bracket were open already.
        let (mut i, mut depth) = (from, 0usize);
        while i < self.end {
            match self.src[i] {
                b'\\' => i += 1,
                b'\'' | b'"' => i = self.quote_end(i)?,
                b'(' => depth += 1,
                b')' if depth == 0 => {
                    return (i + 1 < self.end && self.src[i + 1] == b')').then_some(i);
                }
                b')' => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        None
    }

    /// Goes one character on.
    pub(super) fn skip_char(&mut self) -> Parsed {
        if self.done() {
            return Err(Stuck);
        }
        self.pos += 1;
        while !self.done() && self.at(0) & 0xC0 == 0x80 {
            self.pos += 1;
        }
        Ok(())
    }
}
