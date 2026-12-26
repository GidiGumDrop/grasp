//! Words and what they are made of.

use super::text::is_meta;
use super::{Kind, Parsed, Parser, Stuck};
use grasp_syntax::deep;

impl Parser<'_> {
    /// One word, up to a blank or an operator.
    pub(super) fn word(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.parts(|p| is_meta(p.at(0)))?;
        if self.pos == start {
            return Err(Stuck);
        }
        self.close(Kind::Word, mark, start);
        Ok(())
    }

    /// The parts of a word up to where `ends` says it ends.
    fn parts(&mut self, ends: impl Fn(&Self) -> bool + Copy) -> Parsed {
        let mut plain = self.pos;
        while !self.done() {
            let c = self.at(0);
            let special = match c {
                b'\'' | b'"' | b'`' => true,
                b'$' => self.expands(false),
                b'<' | b'>' => self.at(1) == b'(',
                b'(' => self.pos > plain && b"?*+@!".contains(&self.src[self.pos - 1]),
                _ => false,
            };
            if !special {
                if ends(self) || c == b'\r' && self.at(1) == b'\n' {
                    break;
                }
                self.plain_char()?;
                continue;
            }
            self.flush(plain);
            match c {
                b'\'' => self.single()?,
                b'"' => self.double()?,
                b'`' => self.backquoted()?,
                b'(' => self.pattern_list()?,
                b'$' => deep(|| self.dollar(false))?,
                _ => deep(|| self.commands(2, Kind::Process))?,
            }
            plain = self.pos;
        }
        self.flush(plain);
        Ok(())
    }

    /// One character of plain text, or an escaped one.
    fn plain_char(&mut self) -> Parsed {
        if self.at(0) == b'\\' {
            self.pos += 1;
            // A backslash may be the last thing there is.
            if self.done() {
                return Ok(());
            }
        }
        self.skip_char()
    }

    fn flush(&mut self, plain: usize) {
        if self.pos > plain {
            self.leaf(Kind::Plain, plain);
        }
    }

    /// `(a|b)` after one of `?*+@!`.
    fn pattern_list(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.pos += 1;
        self.nested_parts()?;
        self.expect(")")?;
        self.close(Kind::Other, mark, start);
        Ok(())
    }

    /// Everything up to a `)` that was not opened in it.
    fn nested_parts(&mut self) -> Parsed {
        loop {
            self.parts(|p| matches!(p.at(0), b'(' | b')'))?;
            if self.at(0) != b'(' {
                return Ok(());
            }
            deep(|| self.pattern_list())?;
        }
    }

    /// A regular expression after `=~`: brackets, `|` and the like are part of it.
    pub(super) fn regex(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        loop {
            self.parts(|p| matches!(p.at(0), b' ' | b'\t' | b'\n' | b'(' | b')'))?;
            if self.at(0) != b'(' {
                break;
            }
            deep(|| self.pattern_list())?;
        }
        if self.pos == start {
            return Err(Stuck);
        }
        self.close(Kind::Word, mark, start);
        Ok(())
    }

    fn single(&mut self) -> Parsed {
        let start = self.pos;
        self.pos += 1;
        while self.at(0) != b'\'' {
            self.skip_char()?;
        }
        self.pos += 1;
        self.leaf(Kind::Single, start);
        Ok(())
    }

    /// `$'..'`
    pub(super) fn escaped(&mut self) -> Parsed {
        let start = self.pos;
        self.pos += 2;
        while self.at(0) != b'\'' {
            if self.at(0) == b'\\' {
                self.pos += 1;
            }
            self.skip_char()?;
        }
        self.pos += 1;
        self.leaf(Kind::Escaped, start);
        Ok(())
    }

    /// `".."`
    pub(super) fn double(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.pos += 1;
        self.quoted(Some(b'"'))?;
        self.pos += 1;
        self.close(Kind::Double, mark, start);
        Ok(())
    }

    /// Text in which only `$`, a backquote and a backslash mean something, up to `until` or to
    /// the end of a heredoc.
    pub(super) fn quoted(&mut self, until: Option<u8>) -> Parsed {
        let mut plain = self.pos;
        loop {
            if self.done() {
                self.flush(plain);
                return match until {
                    None => Ok(()),
                    Some(_) => Err(Stuck),
                };
            }
            let c = self.at(0);
            if Some(c) == until {
                self.flush(plain);
                return Ok(());
            }
            if c == b'`' || c == b'$' && self.expands(true) {
                self.flush(plain);
                match c {
                    b'`' => self.backquoted()?,
                    _ => deep(|| self.dollar(true))?,
                }
                plain = self.pos;
            } else {
                self.plain_char()?;
            }
        }
    }

    /// A quote or an expansion in the word of a `${x-..}`, or nothing where that ends.
    pub(super) fn one_part(&mut self, quoted: bool) -> Parsed {
        match self.at(0) {
            b'\'' => self.single(),
            b'"' => self.double(),
            b'`' => self.backquoted(),
            b'$' => deep(|| self.dollar(quoted)),
            _ => Ok(()),
        }
    }

    /// The commands between backquotes, when they can be read where they stand: a backslash there
    /// can hide another level of quoting.
    fn backquoted(&mut self) -> Parsed {
        let start = self.pos;
        self.pos += 1;
        while self.at(0) != b'`' {
            if self.at(0) == b'\\' {
                self.pos += 1;
            }
            self.skip_char()?;
        }
        let inside = (start + 1, self.pos);
        self.pos += 1;
        let (mark, saved) = (self.out.mark(), self.out.save());
        let before = (self.comments.len(), self.lists, self.substitutions);
        let read = self.within(inside.0, inside.1, |p| {
            p.list().is_ok_and(|()| p.done()).then_some(())
        });
        if read.is_none() {
            self.out.restore(saved);
            self.comments.truncate(before.0);
            (self.lists, self.substitutions) = (before.1, before.2);
        }
        self.close(Kind::Substitution, mark, start);
        Ok(())
    }

    /// Commands in brackets that begin after `skip` characters.
    pub(super) fn commands(&mut self, skip: usize, kind: Kind) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.pos += skip;
        self.substitutions += 1;
        let read = self.list();
        self.substitutions -= 1;
        read?;
        self.expect(")")?;
        self.close(kind, mark, start);
        Ok(())
    }
}
