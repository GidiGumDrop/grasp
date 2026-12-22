//! Functions: their modifiers, parameters and results.

use super::*;

impl Parser<'_> {
    /// Whether what is here, whatever its modifiers, is a function.
    pub(super) fn before_fn(&self) -> bool {
        let mut i = 0;
        loop {
            match self.peek(i) {
                T::Fn => return true,
                T::Const | T::Unsafe | T::Str | T::RawStr => {}
                T::Extern => {}
                T::Ident
                    if matches!(self.word(i), "async" | "default" | "final" | "safe" | "gen") => {}
                _ => return false,
            }
            i += 1;
        }
    }

    pub(super) fn function(&mut self, open: Open) -> Parsed {
        let modifiers = self.open();
        while self.kind() != T::Fn {
            self.bump();
        }
        if self.tok(0).start != modifiers.start {
            self.close(Kind::Modifiers, modifiers);
        }
        self.expect(T::Fn)?;
        self.name(Kind::Identifier)?;
        self.type_parameters()?;
        self.parameters()?;
        self.return_type()?;
        self.where_clause()?;
        if self.eat(T::Semi) {
            self.close(Kind::FunctionSignature, open);
        } else {
            self.with_structs(true, Self::block)?;
            self.field(Field::Body);
            self.close(Kind::Function, open);
        }
        Ok(())
    }

    fn parameters(&mut self) -> Parsed {
        let open = self.open();
        self.expect(T::OpenParen)?;
        self.list(T::CloseParen, |p| {
            p.skipped_attributes()?;
            p.parameter()
        })?;
        self.close(Kind::Other, open);
        self.field(Field::Parameters);
        Ok(())
    }

    /// `self` in its forms, `P: T`, `...`, or a type alone, as traits once allowed.
    fn parameter(&mut self) -> Parsed {
        let open = self.open();
        let mut i = usize::from(self.kind() == T::And);
        i += usize::from(self.peek(i) == T::Lifetime);
        i += usize::from(self.peek(i) == T::Mut);
        if self.peek(i) == T::SelfValue && self.peek(i + 1) != T::Colon {
            self.at += i + 1;
            self.close(Kind::SelfParameter, open);
            return Ok(());
        }
        let start = self.save();
        if self.kind() == T::Mut && matches!(self.peek(1), T::Ident | T::SelfValue) {
            self.bump();
        }
        if self.dots().is_some_and(|n| n == 3) {
            self.at += 3;
            self.close(Kind::Other, open);
            return Ok(());
        }
        if self.one_pattern().is_ok() && self.kind() == T::Colon && !self.colons(0) {
            self.field(Field::Pattern);
            self.bump();
            if self.dots().is_some_and(|n| n == 3) {
                self.at += 3;
            } else {
                self.type_()?;
                self.field(Field::Type);
            }
            self.close(Kind::Parameter, open);
            return Ok(());
        }
        let stuck = self.at;
        self.restore(start);
        if self.type_().is_err() || !matches!(self.kind(), T::Comma | T::CloseParen) {
            self.at = self.at.max(stuck);
            return Err(Stuck);
        }
        Ok(())
    }
}
