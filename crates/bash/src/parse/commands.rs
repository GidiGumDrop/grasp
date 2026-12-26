//! Lists, pipelines and simple commands.

use super::text::in_name;
use super::{Kind, Parsed, Parser, Pending, Stuck};
use grasp_syntax::deep;
use grasp_syntax::tree::Field;

/// Words that end a list where a command could begin.
const CLOSING: [&[u8]; 8] = [
    b"then", b"do", b"done", b"fi", b"elif", b"else", b"esac", b"}",
];

/// Commands whose arguments can be assignments.
const DECLARES: [&[u8]; 5] = [b"declare", b"typeset", b"local", b"export", b"readonly"];

impl Parser<'_> {
    /// Commands up to something that cannot begin one: a closing word or bracket, or the end.
    pub(super) fn list(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.lists += 1;
        self.lines()?;
        while !self.list_over() {
            let begins = self.pos;
            let exits = self.bare() == b"exit";
            deep(|| self.and_or())?;
            let top = self.lists == 1 && exits;
            self.blanks();
            match self.at(0) {
                b'&' => {
                    self.pos += 1;
                    self.close(Kind::Background, self.out.mark() - 1, begins);
                }
                b';' if !matches!(self.at(1), b';' | b'&') => self.pos += 1,
                b'\n' => {}
                _ => break,
            }
            if top {
                self.ended = Some(self.pos);
            }
            self.lines()?;
        }
        self.lists -= 1;
        self.close(Kind::List, mark, start);
        Ok(())
    }

    fn list_over(&self) -> bool {
        self.done()
            || self.at(0) == b')'
            || self.at(0) == b';' && matches!(self.at(1), b';' | b'&')
            || CLOSING.contains(&self.bare())
    }

    fn and_or(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.pipeline()?;
        loop {
            self.blanks();
            let kind = match (self.at(0), self.at(1)) {
                (b'&', b'&') => Kind::And,
                (b'|', b'|') => Kind::Or,
                _ => return Ok(()),
            };
            self.pos += 2;
            self.lines()?;
            self.pipeline()?;
            self.close(kind, mark, start);
        }
    }

    fn pipeline(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        let mut negated = false;
        loop {
            match self.bare() {
                b"!" => {
                    negated = !negated;
                    self.pos += 1;
                }
                b"time" => {
                    self.pos += 4;
                    self.blanks();
                    if self.bare() == b"-p" {
                        self.pos += 2;
                    }
                }
                _ => break,
            }
            self.blanks();
        }
        // `!` and `time` may stand alone.
        if self.pos > start && (self.done() || matches!(self.at(0), b'\n' | b';' | b')')) {
            self.close(Kind::Command, mark, start);
            return Ok(());
        }
        let (first, mut several) = (self.pos, false);
        self.command()?;
        loop {
            self.blanks();
            if self.at(0) != b'|' || self.at(1) == b'|' {
                break;
            }
            self.pos += 1 + usize::from(self.at(1) == b'&');
            self.lines()?;
            self.command()?;
            several = true;
        }
        if several {
            self.close(Kind::Pipeline, mark, first);
        }
        if negated {
            self.close(Kind::Not, mark, start);
        }
        Ok(())
    }

    pub(super) fn simple(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        if let Some(name) = self.function_ahead() {
            return self.function(start, name);
        }
        let (mut words, mut declares) = (0, false);
        let mut end;
        loop {
            // What is after its last word is no part of it.
            end = self.pos;
            self.blanks();
            if self.done() {
                break;
            }
            if self.redirect_ahead().is_some() {
                self.redirect()?;
                continue;
            }
            match self.at(0) {
                b'\n' | b';' | b'&' | b'|' | b')' => break,
                b'(' => return Err(Stuck),
                b'<' | b'>' if self.at(1) != b'(' => return Err(Stuck),
                _ => {}
            }
            if (words == 0 || declares || self.array_ahead()) && self.assign_ahead().is_some() {
                self.assign()?;
                continue;
            }
            if words == 0 || declares && words == 1 {
                // `command local x=1` and `builtin local x=1` do the same.
                declares = DECLARES.contains(&self.bare());
            }
            self.word()?;
            words += 1;
        }
        self.pos = end;
        if end == start {
            return Err(Stuck);
        }
        self.close(Kind::Command, mark, start);
        Ok(())
    }

    /// How long the name is, if this is the start of `name() ..`.
    fn function_ahead(&self) -> Option<usize> {
        let name = self.bare();
        if name.is_empty() || name.iter().any(|c| b"='\"$`\\".contains(c)) {
            return None;
        }
        let mut rest = self.src[self.pos + name.len()..self.end].iter();
        let mut next = || rest.find(|c| !matches!(c, b' ' | b'\t'));
        (next() == Some(&b'(') && next() == Some(&b')')).then_some(name.len())
    }

    /// Where the `=` is, if this is the start of an assignment.
    fn assign_ahead(&self) -> Option<usize> {
        let len = self.name_len(0);
        if len == 0 {
            return None;
        }
        let mut at = self.pos + len;
        if at < self.end && self.src[at] == b'[' {
            at = self.closing(at, b'[', b']')? + 1;
        }
        let rest = &self.src[at..self.end];
        match rest {
            [b'=', ..] => Some(at),
            [b'+', b'=', ..] => Some(at + 1),
            _ => None,
        }
    }

    /// Whether this is `x=(`, which is an array wherever it stands.
    fn array_ahead(&self) -> bool {
        self.assign_ahead()
            .is_some_and(|at| self.src.get(at + 1) == Some(&b'('))
    }

    fn assign(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        let equals = self.assign_ahead().ok_or(Stuck)?;
        self.pos += self.name_len(0);
        self.leaf(Kind::Name, start);
        self.field(Field::Name);
        if self.at(0) == b'[' {
            self.index()?;
        }
        self.pos = equals + 1;
        self.value()?;
        self.close(Kind::Assign, mark, start);
        Ok(())
    }

    /// `[..]` after a name, or before the value of an array.
    fn index(&mut self) -> Parsed {
        let end = self.closing(self.pos, b'[', b']').ok_or(Stuck)?;
        let (mark, start) = (self.out.mark(), self.pos);
        self.within(start + 1, end, |p| p.quoted(None))?;
        self.pos = end + 1;
        self.close(Kind::Other, mark, start);
        Ok(())
    }

    /// What follows a `=`, which may be nothing.
    fn value(&mut self) -> Parsed {
        while self.eat("\\\n") {}
        if self.at(0) == b'(' {
            self.array()?;
            self.field(Field::Value);
        } else if !self.at_blank() {
            self.word()?;
            self.field(Field::Value);
        }
        Ok(())
    }

    fn at_blank(&self) -> bool {
        self.done()
            || self.at(0) == b'\r' && self.at(1) == b'\n'
            || super::text::is_meta(self.at(0))
                && !(matches!(self.at(0), b'<' | b'>') && self.at(1) == b'(')
    }

    fn array(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.pos += 1;
        loop {
            self.lines()?;
            if self.eat(")") {
                break;
            }
            let from = self.pos;
            let keyed = self.at(0) == b'['
                && self
                    .closing(self.pos, b'[', b']')
                    .is_some_and(|at| matches!(self.src.get(at + 1), Some(b'=' | b'+')));
            if keyed {
                let mark = self.out.mark();
                self.index()?;
                self.eat("+");
                self.expect("=")?;
                self.value()?;
                self.close(Kind::Assign, mark, from);
            } else {
                self.word()?;
            }
        }
        self.close(Kind::Array, mark, start);
        Ok(())
    }

    /// How long the operator is, with the number or `{name}` before it, if a redirection
    /// begins here.
    fn redirect_ahead(&self) -> Option<usize> {
        let rest = &self.src[self.pos..self.end];
        if rest.starts_with(b"&>>") {
            return Some(3);
        }
        if rest.starts_with(b"&>") {
            return Some(2);
        }
        let mut n = rest.iter().take_while(|c| c.is_ascii_digit()).count();
        if n == 0 && rest.first() == Some(&b'{') {
            let name = rest[1..].iter().take_while(|c| in_name(**c)).count();
            n = match rest.get(1 + name) {
                Some(b'}') if name > 0 => name + 2,
                _ => return None,
            };
        }
        const ALL: [&[u8]; 10] = [
            b"<<<", b"<<-", b"<<", b"<>", b"<&", b">>", b">&", b">|", b"<", b">",
        ];
        let op = ALL.iter().find(|op| rest[n..].starts_with(op))?;
        // `<(..)` is a word.
        let process = op.len() == 1 && rest.get(n + 1) == Some(&b'(');
        (!process).then_some(n + op.len())
    }

    pub(super) fn redirect(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.pos += self.redirect_ahead().ok_or(Stuck)?;
        self.leaf(Kind::Operator, start);
        let op = &self.text[start..self.pos];
        let tabs = op.ends_with("<<-");
        let heredoc = tabs || op.ends_with("<<") && !op.ends_with("<<<");
        self.blanks();
        let word = self.pos;
        self.word()?;
        if heredoc {
            let raw = &self.text[word..self.pos];
            self.heredocs.push(Pending {
                ends: crate::words::unquote(raw),
                tabs,
                literal: raw.contains(['\'', '"', '\\']),
            });
        }
        self.close(Kind::Redirect, mark, start);
        Ok(())
    }

    pub(super) fn redirects(&mut self) -> Parsed {
        loop {
            self.blanks();
            if self.redirect_ahead().is_none() {
                return Ok(());
            }
            self.redirect()?;
        }
    }
}
