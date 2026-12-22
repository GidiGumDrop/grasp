//! Patterns.

use super::*;

impl Parser<'_> {
    /// A pattern, `A | B` included.
    pub(super) fn pattern(&mut self) -> Parsed {
        grasp_syntax::deep(|| {
            let open = self.open();
            let mut alternatives = self.eat(T::Or);
            self.one_pattern()?;
            while self.kind() == T::Or {
                self.bump();
                alternatives = true;
                self.one_pattern()?;
            }
            if alternatives {
                self.close(Kind::OrPattern, open);
            }
            Ok(())
        })
    }

    /// A pattern that no `|` follows, as in a closure's parameters.
    pub(super) fn one_pattern(&mut self) -> Parsed {
        grasp_syntax::deep(|| self.one_pattern_here())
    }

    fn one_pattern_here(&mut self) -> Parsed {
        let open = self.open();
        match self.kind() {
            T::Under => self.leaf(Kind::Other),
            T::Dot => {
                self.at += self.dots().ok_or(Stuck)?;
                if self.range_end_starts() {
                    self.range_end()?;
                }
                self.close(Kind::Other, open);
            }
            T::And => {
                self.bump();
                self.eat(T::Mut);
                self.one_pattern()?;
                self.close(Kind::Other, open);
            }
            T::OpenParen | T::OpenBracket => {
                let close = match self.kind() {
                    T::OpenParen => T::CloseParen,
                    _ => T::CloseBracket,
                };
                self.bump();
                self.list(close, |p| {
                    p.skipped_attributes()?;
                    p.pattern()
                })?;
                self.close(Kind::Other, open);
            }
            T::Mut => {
                self.bump();
                self.one_pattern()?;
                self.close(Kind::MutPattern, open);
            }
            T::Ref => {
                self.bump();
                self.one_pattern()?;
                self.close(Kind::RefPattern, open);
            }
            T::Const => {
                self.bump();
                self.with_structs(true, Self::block)?;
                self.close(Kind::Other, open);
            }
            T::Ident if self.word(0) == "box" && self.peek(1) == T::Ident => {
                self.bump();
                self.one_pattern()?;
                self.close(Kind::Other, open);
            }
            T::Ident | T::SelfValue | T::Super | T::Crate | T::Colon | T::Lt => {
                self.path_pattern(open)?;
            }
            _ => {
                self.literal()?;
                self.maybe_range(open)?;
            }
        }
        Ok(())
    }

    /// `..=b` after the pattern begun at `open`, if it is here.
    fn maybe_range(&mut self, open: Open) -> Parsed {
        let Some(n) = self.dots() else {
            return Ok(());
        };
        self.at += n;
        if self.range_end_starts() {
            self.range_end()?;
        }
        self.close(Kind::Other, open);
        Ok(())
    }

    fn range_end_starts(&self) -> bool {
        self.colons(0)
            || matches!(
                self.kind(),
                T::Int
                    | T::Float
                    | T::Char
                    | T::Str
                    | T::Minus
                    | T::Ident
                    | T::SelfValue
                    | T::Super
                    | T::Crate
                    | T::Lt
                    | T::Const
            )
    }

    fn range_end(&mut self) -> Parsed {
        match self.kind() {
            T::Ident | T::SelfValue | T::Super | T::Crate | T::Colon | T::Lt => self.path(),
            T::Const => {
                self.bump();
                self.with_structs(true, Self::block)
            }
            _ => self.literal(),
        }
    }

    /// What begins with a path: a name, a variant with or without fields, a constant.
    fn path_pattern(&mut self, open: Open) -> Parsed {
        self.path()?;
        match self.kind() {
            T::Bang if self.peek(1).opens() => return self.macro_call(open),
            T::At => {
                self.bump();
                self.one_pattern()?;
                self.close(Kind::CapturedPattern, open);
            }
            T::OpenParen => {
                if self.b.last_kind() == Some(Kind::GenericFunction) {
                    self.generic_type();
                }
                self.field(Field::Type);
                self.bump();
                self.list(T::CloseParen, |p| {
                    p.skipped_attributes()?;
                    p.pattern()
                })?;
                self.close(Kind::TupleStructPattern, open);
            }
            T::OpenBrace => {
                self.type_name();
                self.field(Field::Type);
                self.bump();
                self.list(T::CloseBrace, Self::field_pattern)?;
                self.close(Kind::StructPattern, open);
            }
            _ => self.maybe_range(open)?,
        }
        Ok(())
    }

    /// `a`, `ref mut a`, `a: P`, `0: P` or `..`, inside the braces of a struct pattern.
    fn field_pattern(&mut self) -> Parsed {
        self.skipped_attributes()?;
        let open = self.open();
        if let Some(n) = self.dots() {
            self.at += n;
            self.close(Kind::Other, open);
            return Ok(());
        }
        let named = self.peek(1) == T::Colon;
        if named && matches!(self.kind(), T::Ident | T::Int) {
            self.leaf(Kind::FieldIdentifier);
            self.field(Field::Name);
            self.bump();
            self.pattern()?;
            self.field(Field::Pattern);
        } else {
            self.eat_word("box");
            self.eat(T::Ref);
            self.eat(T::Mut);
            self.name(Kind::ShorthandField)?;
        }
        self.close(Kind::FieldPattern, open);
        Ok(())
    }
}
