//! Expressions down to unary operators, by precedence, and what ends in an arrow function.

use super::*;
use grasp_syntax::scan::Sort;

/// How tightly `in`, `<`, `as` and their like hold.
const RELATION: u8 = 7;

/// Whether an operand can begin with `k`.
pub fn starts_operand(k: T) -> bool {
    match k {
        T::In | T::Instanceof | T::Extends | T::Else | T::Case | T::Default => false,
        k if k.is_word() => true,
        _ => matches!(
            k,
            T::Private
                | T::Number
                | T::Str
                | T::Regex
                | T::Template
                | T::TemplateHead
                | T::OpenParen
                | T::OpenBracket
                | T::OpenBrace
                | T::At
                | T::Bang
                | T::Tilde
                | T::Sign
                | T::Step
                | T::Less
                | T::Times
        ),
    }
}

impl Parser<'_> {
    /// `a, b`: one node.
    pub(super) fn expr(&mut self) -> Parsed {
        let open = self.open();
        self.assign()?;
        if self.kind() == T::Comma {
            while self.eat(T::Comma) {
                self.assign()?;
            }
            self.close(Kind::Other, open);
        }
        Ok(())
    }

    /// An expression without commas.
    pub(super) fn assign(&mut self) -> Parsed {
        grasp_syntax::deep(|| self.assign_here())
    }

    fn assign_here(&mut self) -> Parsed {
        let open = self.open();
        if self.word(0) == "yield" && self.yield_()? {
            return Ok(());
        }
        // An arrow function ends the expression: no operator can follow its body.
        if self.arrow()? {
            return Ok(());
        }
        self.binary(1)?;
        match self.kind() {
            T::Question => {
                self.bump();
                let choice = Within {
                    choice: true,
                    ..Within::default()
                };
                self.inside(choice, Self::assign)?;
                self.expect(T::Colon)?;
                self.assign()?;
                self.close(Kind::Choice, open);
            }
            T::Assign => {
                self.field(Field::Left);
                self.bump();
                self.assign()?;
                self.field(Field::Right);
                self.close(Kind::Assign, open);
            }
            T::Update => {
                self.field(Field::Left);
                self.bump();
                self.assign()?;
                self.field(Field::Right);
                self.close(Kind::Update, open);
            }
            _ => {}
        }
        Ok(())
    }

    /// `yield`, `yield a`, `yield* a`; false if it is a name here.
    fn yield_(&mut self) -> Parsed<bool> {
        let open = self.open();
        if matches!(self.look(1), T::Arrow | T::Assign | T::Dot | T::Colon) {
            return Ok(false);
        }
        self.bump();
        if self.eat(T::Star) || (starts_operand(self.kind()) && !self.begins_line(0)) {
            self.assign()?;
        }
        self.close(Kind::Other, open);
        Ok(true)
    }

    /// How tightly the operator here holds, and what it makes; nothing if none is here.
    fn operator(&mut self) -> Option<(u8, Kind)> {
        match self.kind() {
            T::Greater => self.reread(tokens::greater),
            // `<<` that was tried as the start of a type.
            T::Less if self.starts_with("<<") => self.reread(T::more),
            _ => {}
        }
        Some(match self.kind() {
            T::OrOr | T::Nullish => (1, Kind::Binary),
            T::AndAnd => (2, Kind::Binary),
            T::Or => (3, Kind::Binary),
            T::Caret => (4, Kind::Binary),
            T::And => (5, Kind::Binary),
            T::Equality => (6, Kind::Compare),
            T::Less | T::Greater | T::Relation => (RELATION, Kind::Compare),
            T::In if !self.within.head => (RELATION, Kind::Binary),
            T::Instanceof => (RELATION, Kind::Binary),
            T::Name if matches!(self.word(0), "as" | "satisfies") && !self.begins_line(0) => {
                (RELATION, Kind::As)
            }
            T::Shift => (8, Kind::Binary),
            T::Sign => (9, Kind::Binary),
            T::Star | T::Times => (10, Kind::Binary),
            T::Power => (11, Kind::Binary),
            _ => return None,
        })
    }

    /// An expression whose operators all hold at least as tightly as `min`.
    fn binary(&mut self, min: u8) -> Parsed {
        let open = self.open();
        self.unary()?;
        while let Some((power, kind)) = self.operator() {
            if power < min {
                break;
            }
            if kind == Kind::As {
                let kind = if self.word(0) == "as" {
                    kind
                } else {
                    Kind::Other
                };
                self.bump();
                if !self.eat(T::Const) {
                    self.type_node()?;
                }
                self.close(kind, open);
                continue;
            }
            self.field(Field::Left);
            let right = power + u8::from(self.kind() != T::Power);
            self.bump();
            grasp_syntax::deep(|| self.binary(right))?;
            self.field(Field::Right);
            self.close(kind, open);
        }
        Ok(())
    }

    fn unary(&mut self) -> Parsed {
        let open = self.open();
        let kind = match self.kind() {
            T::Bang | T::Tilde | T::Sign | T::Step | T::Typeof | T::Void | T::Delete => Kind::Other,
            T::Name if self.word(0) == "await" && starts_operand(self.look(1)) => Kind::Await,
            T::Less if !self.jsx => {
                self.bump();
                if !self.eat(T::Const) {
                    self.type_node()?;
                }
                self.close_angle()?;
                grasp_syntax::deep(|| self.unary())?;
                self.close(Kind::Other, open);
                return Ok(());
            }
            _ => {
                self.primary(true)?;
                if self.kind() == T::Step && !self.begins_line(0) {
                    self.bump();
                    self.close(Kind::Other, open);
                }
                return Ok(());
            }
        };
        self.bump();
        grasp_syntax::deep(|| self.unary())?;
        self.close(kind, open);
        Ok(())
    }

    // -- arrow functions ------------------------------------------------------------

    /// Reads an arrow function, if one begins here.
    fn arrow(&mut self) -> Parsed<bool> {
        let open = self.open();
        if self.kind() == T::Name {
            let next = self.look(1);
            if next == T::Arrow {
                self.leaf(Kind::Identifier);
                return self.arrow_body(open).map(|()| true);
            }
            if self.word(0) != "async" || self.begins_line(1) {
                return Ok(false);
            }
            if next == T::Name && self.look(2) == T::Arrow {
                self.bump();
                self.leaf(Kind::Identifier);
                return self.arrow_body(open).map(|()| true);
            }
            if !matches!(next, T::OpenParen | T::Less) {
                return Ok(false);
            }
        } else if !self.may_begin_arrow() {
            return Ok(false);
        }
        if self.plain.contains(&open.start) {
            return Ok(false);
        }
        let start = self.save();
        self.eat(T::Name);
        let read = self.arrow_head();
        let read = match read {
            // `a ? (b) : c => d` is a choice, not a function of `b` that gives a `c`.
            Ok(true) if self.within.choice => {
                self.arrow_body(open).is_ok() && self.kind() == T::Colon
            }
            Ok(_) => return self.arrow_body(open).map(|()| true),
            Err(Stuck) => false,
        };
        if !read {
            self.restore(start);
            self.plain.insert(open.start);
        }
        Ok(read)
    }

    /// Whether the bracket here can be the first of an arrow function's.
    fn may_begin_arrow(&mut self) -> bool {
        match self.kind() {
            T::Less if self.jsx => {
                let name = 1 + usize::from(self.look(1) == T::Const);
                self.look(name) == T::Name
                    && match self.look(name + 1) {
                        T::Comma | T::Assign => true,
                        // `<a extends="b">`
                        T::Extends => !matches!(self.look(name + 2), T::Assign | T::Greater),
                        _ => false,
                    }
            }
            T::Less => true,
            T::OpenParen => match self.look(1) {
                T::CloseParen | T::Ellipsis | T::OpenBrace | T::OpenBracket | T::At => true,
                T::Name | T::This => match self.look(2) {
                    T::Comma | T::Colon | T::Question | T::Assign => true,
                    T::CloseParen => matches!(self.look(3), T::Arrow | T::Colon),
                    _ => false,
                },
                _ => false,
            },
            _ => false,
        }
    }

    /// `<T>(a, b): c` before `=>`; whether it says what it gives.
    fn arrow_head(&mut self) -> Parsed<bool> {
        let result = self.signature()?;
        if self.kind() == T::Arrow && !self.begins_line(0) {
            Ok(result)
        } else {
            Err(Stuck)
        }
    }

    /// `=> a` or `=> { .. }`.
    fn arrow_body(&mut self, open: Open) -> Parsed {
        self.expect(T::Arrow)?;
        if self.kind() == T::OpenBrace {
            self.block()?;
        } else {
            self.assign()?;
        }
        self.field(Field::Body);
        self.close(Kind::Arrow, open);
        Ok(())
    }
}
