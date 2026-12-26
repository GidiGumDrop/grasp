//! Commands that hold others.

use super::{Kind, Parsed, Parser, Stuck};
use grasp_syntax::deep;
use grasp_syntax::tree::Field;

impl Parser<'_> {
    pub(super) fn command(&mut self) -> Parsed {
        self.blanks();
        deep(|| self.any_command())
    }

    fn any_command(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        if self.at(0) == b'(' {
            match self.at(1) == b'(' && self.arithmetic_end(self.pos + 2).is_some() {
                true => {
                    self.computed(2, 2)?;
                    self.out.retag(Kind::Arithmetic, None);
                }
                false => self.commands(1, Kind::Subshell)?,
            }
            return self.redirected(mark, start);
        }
        match self.bare() {
            b"{" => self.group()?,
            b"if" => {
                self.pos += 2;
                self.if_rest(start)?;
                self.expect("fi")?;
            }
            b"while" | b"until" => self.while_loop()?,
            b"for" | b"select" => self.for_loop()?,
            b"case" => self.case()?,
            b"[[" => self.bracket()?,
            b"function" => {
                self.pos += b"function".len();
                self.blanks();
                let len = self.bare().len();
                return match len {
                    0 => Err(Stuck),
                    _ => self.function(start, len),
                };
            }
            b"coproc" => return self.coprocess(),
            b"@test" => return self.bats_test(),
            b"then" | b"do" | b"done" | b"fi" | b"elif" | b"else" | b"esac" | b"}" => {
                return Err(Stuck);
            }
            _ => return self.simple(),
        }
        self.redirected(mark, start)
    }

    /// Redirections after a command that holds others go around it.
    fn redirected(&mut self, mark: usize, start: usize) -> Parsed {
        let after = self.pos;
        let held = self.out.mark();
        self.redirects()?;
        match self.out.mark() > held {
            true => self.close(Kind::Other, mark, start),
            false => self.pos = self.pos.max(after),
        }
        Ok(())
    }

    fn group(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.pos += 1;
        self.list()?;
        self.expect("}")?;
        self.close(Kind::Group, mark, start);
        Ok(())
    }

    fn keyword(&mut self, word: &str) -> Parsed {
        match self.bare() == word.as_bytes() {
            true => self.expect(word),
            false => Err(Stuck),
        }
    }

    /// An `if` from its condition on, up to its `fi`.
    fn if_rest(&mut self, start: usize) -> Parsed {
        let mark = self.out.mark();
        self.list()?;
        self.field(Field::Condition);
        self.keyword("then")?;
        self.list()?;
        self.field(Field::Body);
        let other = self.pos;
        if self.bare() == b"elif" {
            self.pos += 4;
            deep(|| self.if_rest(other))?;
            self.field(Field::Alternative);
        } else if self.bare() == b"else" {
            self.pos += 4;
            self.list()?;
            self.field(Field::Alternative);
        }
        self.close(Kind::If, mark, start);
        Ok(())
    }

    fn while_loop(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.pos += 5;
        self.list()?;
        self.field(Field::Condition);
        self.do_block()?;
        self.close(Kind::Loop, mark, start);
        Ok(())
    }

    fn do_block(&mut self) -> Parsed {
        self.keyword("do")?;
        self.list()?;
        self.keyword("done")?;
        self.field(Field::Body);
        Ok(())
    }

    fn for_loop(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.pos += self.bare().len();
        self.blanks();
        let counts = self.at(0) == b'(' && self.at(1) == b'(';
        if counts {
            self.computed(2, 2)?;
        } else {
            let (from, len) = (self.pos, self.bare().len());
            self.pos += len;
            self.leaf(Kind::Name, from);
            self.field(Field::Name);
            self.lines()?;
            if self.bare() == b"in" {
                self.pos += 2;
                self.for_words()?;
            }
        }
        self.blanks();
        self.eat(";");
        self.lines()?;
        match self.at(0) {
            b'{' => {
                self.group()?;
                self.field(Field::Body);
            }
            _ => self.do_block()?,
        }
        let kind = if counts { Kind::Loop } else { Kind::For };
        self.close(kind, mark, start);
        Ok(())
    }

    fn for_words(&mut self) -> Parsed {
        loop {
            self.blanks();
            if self.done() || matches!(self.at(0), b';' | b'\n') {
                return Ok(());
            }
            self.word()?;
            self.field(Field::List);
        }
    }

    fn case(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.pos += 4;
        self.blanks();
        self.word()?;
        self.field(Field::Value);
        self.lines()?;
        self.keyword("in")?;
        loop {
            self.lines()?;
            if self.bare() == b"esac" {
                self.pos += 4;
                break;
            }
            self.case_item()?;
        }
        self.close(Kind::Case, mark, start);
        Ok(())
    }

    fn case_item(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.eat("(");
        loop {
            self.blanks();
            self.word()?;
            self.field(Field::Pattern);
            self.blanks();
            if self.eat(")") {
                break;
            }
            self.expect("|")?;
        }
        self.list()?;
        self.field(Field::Body);
        // The last one may do without.
        let ended = self.eat(";;&") || self.eat(";;") || self.eat(";&");
        if !ended && self.bare() != b"esac" {
            return Err(Stuck);
        }
        self.close(Kind::CaseItem, mark, start);
        Ok(())
    }

    /// The function whose name is the next `len` characters.
    pub(super) fn function(&mut self, start: usize, len: usize) -> Parsed {
        let (mark, name) = (self.out.mark(), self.pos);
        self.pos += len;
        self.leaf(Kind::Name, name);
        self.field(Field::Name);
        self.blanks();
        if self.eat("(") {
            self.blanks();
            self.expect(")")?;
        }
        self.lines()?;
        self.command()?;
        self.field(Field::Body);
        self.close(Kind::Function, mark, start);
        Ok(())
    }

    /// `coproc x { .. }` and `coproc cmd`.
    fn coprocess(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.pos += b"coproc".len();
        self.blanks();
        let before = self.pos;
        self.pos += self.name_len(0);
        self.blanks();
        let compound: [&[u8]; 7] = [b"{", b"while", b"until", b"for", b"if", b"case", b"[["];
        if self.at(0) != b'(' && !compound.contains(&self.bare()) {
            self.pos = before;
        }
        self.command()?;
        self.close(Kind::Background, mark, start);
        Ok(())
    }

    /// `@test "what it says" { .. }`. Its name is all there is up to the last ` {` of the line.
    fn bats_test(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.pos += b"@test".len();
        self.blanks();
        let name = self.pos;
        let line = &self.src[name..self.end];
        let line = line.split(|&c| c == b'\n').next().unwrap_or(line);
        let is_blank = |c: u8| matches!(c, b' ' | b'\t');
        let opens = |i: &usize| line[*i] == b'{' && is_blank(line[i - 1]);
        let brace = (1..line.len()).rev().find(opens).ok_or(Stuck)?;
        let len = line[..brace].iter().rposition(|&c| !is_blank(c));
        self.pos += len.ok_or(Stuck)? + 1;
        self.leaf(Kind::Name, name);
        self.field(Field::Name);
        self.pos = name + brace;
        let body = (self.out.mark(), self.pos);
        self.group()?;
        self.redirected(body.0, body.1)?;
        self.field(Field::Body);
        self.close(Kind::BatsTest, mark, start);
        Ok(())
    }

    /// `[[ .. ]]`: its operators and brackets are words like the others.
    fn bracket(&mut self) -> Parsed {
        let (mark, start) = (self.out.mark(), self.pos);
        self.pos += 2;
        let mut regex = false;
        loop {
            self.lines()?;
            let word = self.pos;
            if self.bare() == b"]]" {
                self.pos += 2;
                break;
            }
            if regex {
                self.regex()?;
                regex = false;
                continue;
            }
            regex = self.bare() == b"=~";
            let ops = ["&&", "||", "(", ")", "<", ">"];
            match ops.iter().any(|op| self.eat(op)) {
                true => self.leaf(Kind::Operator, word),
                false => self.word()?,
            }
        }
        self.close(Kind::Bracket, mark, start);
        Ok(())
    }
}
