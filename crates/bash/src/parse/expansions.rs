//! What a `$` can begin.

use super::text::starts_name;
use super::{Kind, Parsed, Parser, Stuck};
use grasp_syntax::tree::Field;

/// Names of one character that the shell sets.
const SPECIAL: &[u8] = b"@*#?-$!";

impl Parser<'_> {
    /// Whether the `$` here is more than a character.
    pub(super) fn expands(&self, quoted: bool) -> bool {
        match self.at(1) {
            b'(' | b'{' | b'[' => true,
            b'\'' | b'"' => !quoted,
            c => starts_name(c) || c.is_ascii_digit() || SPECIAL.contains(&c),
        }
    }

    pub(super) fn dollar(&mut self, quoted: bool) -> Parsed {
        match self.at(1) {
            b'(' if self.at(2) == b'(' && self.arithmetic_end(self.pos + 3).is_some() => {
                self.computed(3, 2)
            }
            b'(' => self.commands(2, Kind::Substitution),
            b'[' => {
                let end = self.closing(self.pos + 1, b'[', b']').ok_or(Stuck)?;
                self.computed_to(2, end, 1)
            }
            b'{' => self.braced(quoted),
            b'\'' => self.escaped(),
            b'"' => {
                self.pos += 1;
                self.double()
            }
            _ => {
                let start = self.pos;
                self.pos += 1;
                let len = self.name_len(0).max(1);
                self.name(len);
                self.close(Kind::Variable, self.out.mark() - 1, start);
                Ok(())
            }
        }
    }

    fn name(&mut self, len: usize) {
        let start = self.pos;
        self.pos += len;
        self.leaf(Kind::Name, start);
        self.field(Field::Name);
    }

    /// `$((..))`, and `((..))` with one character less before it.
    pub(super) fn computed(&mut self, before: usize, after: usize) -> Parsed {
        let end = self.arithmetic_end(self.pos + before).ok_or(Stuck)?;
        self.computed_to(before, end, after)
    }

    fn computed_to(&mut self, before: usize, end: usize, after: usize) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.within(start + before, end, |p| p.quoted(None))?;
        self.pos = end + after;
        self.close(Kind::Computed, mark, start);
        Ok(())
    }

    /// `${..}`
    fn braced(&mut self, quoted: bool) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.pos += 2;
        // `${ cmd; }` gives what the commands print, without a shell of their own.
        if matches!(self.at(0), b' ' | b'\t' | b'\n' | b'|') {
            self.pos += 1;
            self.list()?;
            self.expect("}")?;
            self.close(Kind::Substitution, mark, start);
            return Ok(());
        }
        let first = self.at(0);
        let next = self.at(1);
        let named = starts_name(next) || next.is_ascii_digit() || SPECIAL.contains(&next);
        let prefix = match first {
            b'!' => named,
            // `${#-x}` is `$#` with a default, `${#-}` the length of `$-`.
            b'#' => {
                starts_name(next)
                    || next.is_ascii_digit()
                    || matches!(next, b'@' | b'*')
                    || named && self.at(2) == b'}'
            }
            _ => false,
        };
        if prefix {
            self.pos += 1;
            self.leaf(Kind::Operator, self.pos - 1);
        }
        self.parameter()?;
        if self.at(0) == b'[' {
            let end = self.closing(self.pos, b'[', b']').ok_or(Stuck)?;
            let (mark, start) = (self.out.mark(), self.pos);
            self.within(start + 1, end, |p| p.quoted(None))?;
            self.pos = end + 1;
            self.close(Kind::Other, mark, start);
        }
        self.operand(quoted)?;
        self.expect("}")?;
        self.close(Kind::Variable, mark, start);
        Ok(())
    }

    fn parameter(&mut self) -> Parsed {
        let mut len = self.name_len(0);
        while len == 0 && self.at(len).is_ascii_digit() {
            len += 1;
            while self.at(len).is_ascii_digit() {
                len += 1;
            }
        }
        if len == 0 && SPECIAL.contains(&self.at(0)) {
            len = 1;
        }
        if len > 0 {
            self.name(len);
        }
        Ok(())
    }

    /// What `${x` goes on with: an operator and a word for it.
    fn operand(&mut self, quoted: bool) -> Parsed {
        if self.at(0) == b'}' {
            return Ok(());
        }
        if self.done() {
            return Err(Stuck);
        }
        let start = self.pos;
        while self.pos < start + 2 && b":-=?+#%/^,@*".contains(&self.at(0)) {
            self.pos += 1;
            let two = [self.src[start], self.at(0)];
            if two[0] != b':' && two[0] != two[1] {
                break;
            }
        }
        // In `"${x:-it's}"` the quote is only a character, in `"${x#'a'}"` it is not.
        let quotes = !quoted || b"#%/^,".contains(&self.src[start]);
        self.leaf(Kind::Operator, start);
        self.field(Field::Function);
        let (mark, start) = (self.out.mark(), self.pos);
        self.operand_parts(quotes, quoted)?;
        self.close(Kind::Word, mark, start);
        self.field(Field::Value);
        Ok(())
    }

    fn operand_parts(&mut self, quotes: bool, quoted: bool) -> Parsed {
        while self.at(0) != b'}' {
            let start = self.pos;
            // One of these at a time, with the text before it.
            while !matches!(self.at(0), b'}' | b'"' | b'`')
                && !(self.at(0) == b'\'' && quotes)
                && !(self.at(0) == b'$' && self.expands(!quotes))
            {
                if self.at(0) == b'\\' {
                    self.pos += 1;
                }
                self.skip_char()?;
            }
            if self.pos > start {
                self.leaf(Kind::Plain, start);
            }
            self.one_part(quoted)?;
        }
        Ok(())
    }
}
