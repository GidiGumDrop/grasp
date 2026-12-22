//! Rust source to tokens. Punctuation is one character a token: the parser joins `=` and `=`
//! into `==` where they touch, and need not split the `>>` that closes two type lists.

use super::tokens::{T, keyword};
use grasp_syntax::scan::{Scanner, Sort, Tokens, name_start, name_start_byte};
use std::ops::{Deref, DerefMut};

struct Lexer<'s> {
    scan: Scanner<'s, T>,
    /// The brackets still open, as indices of tokens.
    open: Vec<u32>,
}

impl<'s> Deref for Lexer<'s> {
    type Target = Scanner<'s, T>;

    fn deref(&self) -> &Scanner<'s, T> {
        &self.scan
    }
}

impl DerefMut for Lexer<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.scan
    }
}

/// The tokens of `text`, or the offset of what is not one.
pub fn lex(text: &str) -> Result<Tokens<T>, u32> {
    let mut l = Lexer {
        scan: Scanner::new(text),
        open: vec![],
    };
    if l.rest().starts_with(b"#!") && !text[l.at + 2..].trim_start().starts_with('[') {
        l.line_end();
    }
    while l.token()? {}
    if let Some(&i) = l.open.last() {
        return Err(l.out.all[i as usize].start);
    }
    Ok(l.scan.finish())
}

impl Lexer<'_> {
    /// Reads one token, or the space or comment before one; false at the end.
    fn token(&mut self) -> Result<bool, u32> {
        let start = self.at;
        let Some(&b) = self.src.get(start) else {
            return Ok(false);
        };
        match b {
            b'\n' => self.newline(),
            b' ' | b'\t' | b'\r' | 0x0b | 0x0c => self.at += 1,
            b'/' if self.peek(1) == b'/' => {
                self.line_end();
                self.comment(start);
            }
            b'/' if self.peek(1) == b'*' => self.block_comment()?,
            b'"' => self.string(start)?,
            b'\'' => self.quote(start)?,
            b'0'..=b'9' => self.number(start),
            b'r' | b'b' | b'c' if self.prefixed(start)? => {}
            b'a'..=b'z' | b'A'..=b'Z' | b'_' | 0x80.. => self.word(start)?,
            _ => self.punctuation(b)?,
        }
        Ok(true)
    }

    fn block_comment(&mut self) -> Result<(), u32> {
        let start = self.at;
        let mut depth = 0;
        loop {
            match (self.peek(0), self.peek(1)) {
                (b'/', b'*') => {
                    depth += 1;
                    self.at += 2;
                }
                (b'*', b'/') => {
                    depth -= 1;
                    self.at += 2;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {
                    self.at += 1;
                    let next = memchr::memchr2(b'/', b'*', self.rest());
                    self.at += next.ok_or(start as u32)?;
                }
            }
        }
        self.note_lines(start);
        self.comment(start);
        Ok(())
    }

    /// A string whose opening quote is here.
    fn string(&mut self, start: usize) -> Result<(), u32> {
        self.at += 1;
        self.quoted(b'"', start)?;
        self.note_lines(start);
        self.push(T::Str, start);
        Ok(())
    }

    /// A raw string, from its first `#` or quote; false when it is not one.
    fn raw_string(&mut self, start: usize) -> Result<bool, u32> {
        let from = self.at;
        while self.peek(0) == b'#' {
            self.at += 1;
        }
        let hashes = self.at - from;
        if self.peek(0) != b'"' {
            self.at = from;
            return Ok(false);
        }
        self.at += 1;
        loop {
            let i = memchr::memchr(b'"', self.rest()).ok_or(start as u32)?;
            self.at += i + 1;
            let after = self.rest().iter().take(hashes);
            if after.filter(|&&b| b == b'#').count() == hashes {
                self.at += hashes;
                break;
            }
        }
        self.note_lines(start);
        self.push(T::RawStr, start);
        Ok(true)
    }

    /// `r".."`, `b".."`, `br".."`, `c".."`, `cr".."`, `b'x'` and `r#name`; false for a plain name.
    fn prefixed(&mut self, start: usize) -> Result<bool, u32> {
        let (first, second) = (self.peek(0), self.peek(1));
        match (first, second) {
            (b'r', b'"' | b'#') => {
                self.at += 1;
                if self.raw_string(start)? {
                    return Ok(true);
                }
                if second == b'#' {
                    self.at += 1;
                    self.name();
                    self.push(T::Ident, start);
                    return Ok(true);
                }
                self.at = start;
                Ok(false)
            }
            (b'b' | b'c', b'"') => {
                self.at += 1;
                self.string(start)?;
                Ok(true)
            }
            (b'b' | b'c', b'r') if matches!(self.peek(2), b'"' | b'#') => {
                self.at += 2;
                let raw = self.raw_string(start)?;
                if !raw {
                    self.at = start;
                }
                Ok(raw)
            }
            (b'b', b'\'') => {
                self.at += 1;
                self.quote(start)?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// A character, or a lifetime.
    fn quote(&mut self, start: usize) -> Result<(), u32> {
        self.at += 1;
        let bad = start as u32;
        if self.peek(0) == b'\\' {
            // Past the character escaped, which may be a quote.
            self.at += 2;
            let end = memchr::memchr2(b'\'', b'\n', self.rest());
            self.at += end.ok_or(bad)? + 1;
            self.push(T::Char, start);
            return Ok(());
        }
        let c = self.character().ok_or(bad)?;
        if self.peek(c.len_utf8()) == b'\'' {
            self.at += c.len_utf8() + 1;
            self.push(T::Char, start);
        } else if name_start(c) {
            if self.rest().starts_with(b"r#") {
                self.at += 2;
            }
            self.name();
            self.push(T::Lifetime, start);
        } else {
            // A letter and the marks on it.
            let end = memchr::memchr2(b'\'', b'\n', self.rest()).ok_or(bad)?;
            if end > 32 || self.src[self.at + end] == b'\n' {
                return Err(bad);
            }
            self.at += end + 1;
            self.push(T::Char, start);
        }
        Ok(())
    }

    fn number(&mut self, start: usize) {
        let mut kind = T::Int;
        self.digits();
        // `pair.0.1`: the number is a field's. After `..` it is not.
        let field = match self.out.all.as_slice() {
            [.., a, b] => b.kind == T::Dot && !(a.kind == T::Dot && a.end == b.start),
            _ => false,
        };
        if field {
            self.push(kind, start);
            return;
        }
        let radix = self.at == start + 1
            && self.src[start] == b'0'
            && matches!(self.peek(0), b'x' | b'o' | b'b');
        if !radix {
            let next = self.peek(1);
            // Not a range, nor the method of a number.
            let method = next == b'.' || name_start_byte(next);
            if self.peek(0) == b'.' && !method {
                kind = T::Float;
                self.at += 1;
                self.digits();
            }
            let sign = usize::from(matches!(self.peek(1), b'+' | b'-'));
            if matches!(self.peek(0), b'e' | b'E') && self.peek(1 + sign).is_ascii_digit() {
                kind = T::Float;
                self.at += 1 + sign;
                self.digits();
            }
        }
        // The rest of a number in another base, and a type: `0xffu8`.
        self.name();
        self.push(kind, start);
    }

    fn word(&mut self, start: usize) -> Result<(), u32> {
        if self.peek(0) >= 0x80 {
            let c = self.character().unwrap_or(' ');
            if c.is_whitespace() || matches!(c, '\u{200e}' | '\u{200f}') {
                self.at += c.len_utf8();
                return Ok(());
            }
            if !name_start(c) {
                return Err(start as u32);
            }
        }
        self.name();
        let kind = keyword(&self.src[start..self.at]);
        self.push(kind, start);
        Ok(())
    }

    fn punctuation(&mut self, b: u8) -> Result<(), u32> {
        let start = self.at;
        self.at += 1;
        let kind = match b {
            b'(' => T::OpenParen,
            b'[' => T::OpenBracket,
            b'{' => T::OpenBrace,
            b')' => T::CloseParen,
            b']' => T::CloseBracket,
            b'}' => T::CloseBrace,
            b'+' => T::Plus,
            b'-' => T::Minus,
            b'*' => T::Star,
            b'/' => T::Slash,
            b'%' => T::Percent,
            b'^' => T::Caret,
            b'!' => T::Bang,
            b'&' => T::And,
            b'|' => T::Or,
            b'=' => T::Eq,
            b'<' => T::Lt,
            b'>' => T::Gt,
            b'@' => T::At,
            b'.' => T::Dot,
            b',' => T::Comma,
            b';' => T::Semi,
            b':' => T::Colon,
            b'#' => T::Pound,
            b'$' => T::Dollar,
            b'?' => T::Question,
            b'~' => T::Tilde,
            _ => return Err(start as u32),
        };
        let here = self.out.all.len() as u32;
        let wants = match kind {
            T::CloseParen => T::OpenParen,
            T::CloseBracket => T::OpenBracket,
            T::CloseBrace => T::OpenBrace,
            _ => {
                if kind.opens() {
                    self.open.push(here);
                }
                self.push(kind, start);
                return Ok(());
            }
        };
        let open = self.open.pop().ok_or(start as u32)?;
        let opened = &mut self.out.all[open as usize];
        if opened.kind != wants {
            return Err(start as u32);
        }
        opened.end = here;
        self.push(kind, start);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{T, lex};
    use grasp_syntax::scan::Sort;

    fn kinds(s: &str) -> Vec<(T, &str)> {
        let tokens = lex(s).map(|t| t.all).unwrap_or_default();
        tokens
            .iter()
            .filter(|t| t.kind != T::Eof && !t.kind.opens())
            .map(|t| (t.kind, &s[t.start as usize..t.end as usize]))
            .collect()
    }

    #[test]
    fn numbers_fields_and_ranges() {
        assert_eq!(
            kinds("1.0 1. 1..2 a.0.1 1.max 0xfeu8 1e-5 1f32"),
            [
                (T::Float, "1.0"),
                (T::Float, "1."),
                (T::Int, "1"),
                (T::Dot, "."),
                (T::Dot, "."),
                (T::Int, "2"),
                (T::Ident, "a"),
                (T::Dot, "."),
                (T::Int, "0"),
                (T::Dot, "."),
                (T::Int, "1"),
                (T::Int, "1"),
                (T::Dot, "."),
                (T::Ident, "max"),
                (T::Int, "0xfeu8"),
                (T::Float, "1e-5"),
                (T::Int, "1f32"),
            ]
        );
    }

    #[test]
    fn quotes_of_every_sort() {
        assert_eq!(
            kinds(r##"'a' 'a '\'' b'\\' "\"" r#"""# br"\" r#type cr"" '"' bar"##),
            [
                (T::Char, "'a'"),
                (T::Lifetime, "'a"),
                (T::Char, r"'\''"),
                (T::Char, r"b'\\'"),
                (T::Str, r#""\"""#),
                (T::RawStr, r###"r#"""#"###),
                (T::RawStr, r#"br"\""#),
                (T::Ident, "r#type"),
                (T::RawStr, r#"cr"""#),
                (T::Char, "'\"'"),
                (T::Ident, "bar"),
            ]
        );
    }

    #[test]
    fn comments_nest_and_lines_are_counted() {
        let t = lex("a /* /* \n */ */ b // c\n\"\n\"").ok();
        let t = t.map(|t| (t.all.len(), t.lines, t.comments));
        assert_eq!(t, Some((4, vec![0, 9, 23, 25], vec![(2, 15), (18, 22)])));
    }

    #[test]
    fn what_does_not_close_is_an_error() {
        assert_eq!(lex("a (b]").err(), Some(4));
        assert_eq!(lex("a (b").err(), Some(2));
        assert_eq!(lex("a )").err(), Some(2));
        assert_eq!(lex("\"a").err(), Some(0));
        assert_eq!(lex("/* a").err(), Some(0));
        assert_eq!(lex("a \\ b").err(), Some(2));
    }
}
