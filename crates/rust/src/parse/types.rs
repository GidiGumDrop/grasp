//! Types, their parameters and bounds.

use super::*;

const PRIMITIVE: [&str; 17] = [
    "bool", "char", "f32", "f64", "i128", "i16", "i32", "i64", "i8", "isize", "str", "u128", "u16",
    "u32", "u64", "u8", "usize",
];

impl Parser<'_> {
    /// Whether a type can begin here.
    pub(super) fn type_starts(&self) -> bool {
        matches!(
            self.kind(),
            T::Ident
                | T::Under
                | T::SelfValue
                | T::Super
                | T::Crate
                | T::Colon
                | T::And
                | T::Star
                | T::OpenParen
                | T::OpenBracket
                | T::Bang
                | T::Impl
                | T::Fn
                | T::Unsafe
                | T::Extern
                | T::For
                | T::Lt
                | T::Question
        )
    }

    /// A type, `A + B` included.
    pub(super) fn type_(&mut self) -> Parsed {
        grasp_syntax::deep(|| {
            let open = self.open();
            if self.kind() == T::Lifetime {
                self.leaf(Kind::Lifetime);
            } else {
                self.one_type()?;
            }
            self.more_bounds(open)
        })
    }

    /// `+ B + C` after the type begun at `open`.
    fn more_bounds(&mut self, open: Open) -> Parsed {
        if self.kind() != T::Plus || self.pair(0, T::Plus, T::Eq) {
            return Ok(());
        }
        while self.eat(T::Plus) {
            if self.kind() == T::Lifetime || self.bound_starts() {
                self.bound()?;
            }
        }
        self.close(Kind::Bounded, open);
        Ok(())
    }

    /// A type that no `+` follows, as after `as` and `&`.
    pub(super) fn one_type(&mut self) -> Parsed {
        grasp_syntax::deep(|| self.one_type_here())
    }

    fn one_type_here(&mut self) -> Parsed {
        let open = self.open();
        match self.kind() {
            T::And => {
                self.bump();
                if self.kind() == T::Lifetime {
                    self.leaf(Kind::Lifetime);
                }
                self.eat(T::Mut);
                self.one_type()?;
                self.field(Field::Type);
                self.close(Kind::Reference, open);
            }
            T::OpenBracket if self.peek(1) == T::Const && self.peek(2) == T::CloseBracket => {
                self.bound()?;
            }
            T::Star => {
                self.bump();
                if !self.eat(T::Const) {
                    self.expect(T::Mut)?;
                }
                self.one_type()?;
                self.field(Field::Type);
                self.close(Kind::Pointer, open);
            }
            T::OpenParen => {
                self.bump();
                self.list(T::CloseParen, Self::type_)?;
                self.close(Kind::Other, open);
            }
            T::OpenBracket => {
                self.bump();
                self.type_()?;
                if self.eat(T::Semi) {
                    self.with_structs(true, Self::expr)?;
                }
                self.expect(T::CloseBracket)?;
                self.close(Kind::Other, open);
            }
            T::Bang => self.leaf(Kind::Other),
            T::Impl => self.trait_object(open)?,
            T::Fn | T::Unsafe | T::Extern => self.function_type(open)?,
            T::For => {
                self.for_lifetimes()?;
                if matches!(self.kind(), T::Fn | T::Unsafe | T::Extern) {
                    self.function_type(open)?;
                } else {
                    self.bound()?;
                }
            }
            T::Question | T::Tilde => self.bound()?,
            T::Ident if self.word(0) == "dyn" && self.names_bound(1) => self.trait_object(open)?,
            _ => self.named_type(open)?,
        }
        Ok(())
    }

    /// `dyn A` or `impl A`.
    fn trait_object(&mut self, open: Open) -> Parsed {
        self.bump();
        let bounds = self.open();
        self.bound()?;
        self.more_bounds(bounds)?;
        self.field(Field::Trait);
        self.close(Kind::TraitObject, open);
        Ok(())
    }

    /// Whether what follows `dyn` is a bound, so that it is not itself a name.
    fn names_bound(&self, ahead: usize) -> bool {
        matches!(
            self.peek(ahead),
            T::Ident
                | T::Lifetime
                | T::For
                | T::Question
                | T::OpenParen
                | T::Crate
                | T::SelfValue
                | T::Super
                | T::Lt
        ) && !(self.peek(ahead) == T::Lt && self.peek(ahead + 1) == T::Lifetime)
    }

    pub(super) fn for_lifetimes(&mut self) -> Parsed {
        let mark = self.b.mark();
        self.expect(T::For)?;
        self.type_parameters()?;
        self.b.forget(mark);
        Ok(())
    }

    /// `unsafe extern "C" fn(A, b: B) -> C`.
    fn function_type(&mut self, open: Open) -> Parsed {
        self.eat(T::Unsafe);
        if self.eat(T::Extern) {
            let _ = self.eat(T::Str) || self.eat(T::RawStr);
        }
        self.expect(T::Fn)?;
        self.type_list()?;
        self.close(Kind::Other, open);
        Ok(())
    }

    /// `(A, name: B, ...) -> C`.
    fn type_list(&mut self) -> Parsed {
        self.expect(T::OpenParen)?;
        self.list(T::CloseParen, |p| {
            p.skipped_attributes()?;
            let named = matches!(p.kind(), T::Ident | T::Under | T::SelfValue)
                && p.peek(1) == T::Colon
                && !p.colons(1);
            if named {
                p.at += 2;
            }
            // `...`, whatever else the function is given.
            if let Some(n) = p.dots() {
                p.at += n;
                return Ok(());
            }
            p.type_()
        })?;
        // A `+` after it goes on with the bounds this type is one of.
        if self.arrow() {
            self.at += 2;
            self.one_type()?;
        }
        Ok(())
    }

    /// `-> T`, if it is here.
    pub(super) fn return_type(&mut self) -> Parsed {
        if self.arrow() {
            self.at += 2;
            self.type_()?;
            self.field(Field::Result);
        }
        Ok(())
    }

    /// A path to a type, with what it is given: `a::B<C>::D`, `Fn(A) -> B`, or a macro.
    fn named_type(&mut self, open: Open) -> Parsed {
        let single = !self.colons(1);
        if self.kind() == T::Lt {
            self.qualified()?;
        } else if single && PRIMITIVE.binary_search(&self.word(0)).is_ok() {
            self.leaf(Kind::PrimitiveType);
        } else if single && matches!(self.kind(), T::Ident | T::Under) {
            self.leaf(Kind::TypeIdentifier);
        } else {
            self.type_path()?;
        }
        loop {
            // `A::<B>` is `A<B>`.
            if self.colons(0) && matches!(self.peek(2), T::Lt | T::OpenParen) {
                self.at += 2;
            }
            // `x as u8 <= y` compares.
            if self.kind() == T::Lt && !self.pair(0, T::Lt, T::Eq) {
                self.field(Field::Type);
                self.type_arguments()?;
                self.close(Kind::GenericType, open);
            } else if self.kind() == T::OpenParen {
                self.type_list()?;
                self.close(Kind::Other, open);
                return Ok(());
            } else if self.colons(0) {
                self.at += 2;
                self.field(Field::Path);
                self.type_segment()?;
                self.close(Kind::ScopedTypeIdentifier, open);
            } else if self.kind() == T::Bang && self.peek(1).opens() {
                return self.macro_call(open);
            } else {
                return Ok(());
            }
        }
    }

    fn type_segment(&mut self) -> Parsed {
        match self.kind() {
            T::Ident => self.leaf(Kind::TypeIdentifier),
            T::Super => self.leaf(Kind::Super),
            T::SelfValue => self.leaf(Kind::SelfValue),
            _ => return Err(Stuck),
        }
        self.field(Field::Name);
        Ok(())
    }

    /// The names of a path up to its first type arguments: all but the last are not types.
    fn type_path(&mut self) -> Parsed {
        self.simple_path()?;
        if self.b.last_kind() == Some(Kind::ScopedIdentifier) {
            self.type_name();
        }
        Ok(())
    }

    // -- bounds ---------------------------------------------------------------------

    fn bound_starts(&self) -> bool {
        self.type_starts() || matches!(self.kind(), T::Tilde | T::Const | T::Use)
    }

    /// `: A + 'a + ?B`, the bounds of what comes before.
    pub(super) fn bounds(&mut self) -> Parsed {
        let open = self.open();
        self.expect(T::Colon)?;
        while self.kind() == T::Lifetime || self.bound_starts() {
            self.bound()?;
            if !self.eat(T::Plus) {
                break;
            }
        }
        self.close(Kind::Other, open);
        self.field(Field::Bounds);
        Ok(())
    }

    fn bound(&mut self) -> Parsed {
        let open = self.open();
        match self.kind() {
            T::Lifetime => {
                self.leaf(Kind::Lifetime);
                return Ok(());
            }
            // `use<'a, T>` captures them.
            T::Use => {
                let mark = self.b.mark();
                self.bump();
                self.type_arguments()?;
                self.b.forget(mark);
                self.close(Kind::Lifetime, open);
                return Ok(());
            }
            T::Question => {
                self.bump();
                self.one_type()?;
                self.close(Kind::Other, open);
                return Ok(());
            }
            T::Tilde => {
                self.bump();
                self.expect(T::Const)?;
            }
            T::Const => self.bump(),
            T::OpenBracket if self.peek(1) == T::Const => self.skip_brackets()?,
            T::Ident if self.word(0) == "async" => self.bump(),
            T::OpenParen => {
                self.bump();
                self.bound()?;
                return self.expect(T::CloseParen);
            }
            _ => {}
        }
        self.one_type()
    }

    // -- parameters -----------------------------------------------------------------

    /// `<'a, T: A = B, const N: usize = 1>`, if it is here.
    pub(super) fn type_parameters(&mut self) -> Parsed {
        let open = self.open();
        if !self.eat(T::Lt) {
            return Ok(());
        }
        self.list(T::Gt, |p| {
            p.skipped_attributes()?;
            let open = p.open();
            if p.eat(T::Const) {
                p.name(Kind::Identifier)?;
                p.expect(T::Colon)?;
                p.type_()?;
                if p.eat(T::Eq) {
                    p.type_argument()?;
                }
            } else {
                match p.kind() {
                    T::Lifetime => {
                        p.leaf(Kind::Lifetime);
                        p.field(Field::Name);
                    }
                    _ => p.name(Kind::TypeIdentifier)?,
                }
                if p.kind() == T::Colon {
                    p.bounds()?;
                }
                if p.eat(T::Eq) {
                    p.type_()?;
                }
            }
            p.close(Kind::Other, open);
            Ok(())
        })?;
        self.close(Kind::Other, open);
        self.field(Field::TypeParameters);
        Ok(())
    }

    /// `where A: B, ..`, if it is here. Nothing reads it.
    pub(super) fn where_clause(&mut self) -> Parsed {
        if !self.eat(T::Where) {
            return Ok(());
        }
        let mark = self.b.mark();
        while !matches!(self.kind(), T::OpenBrace | T::Semi | T::Eq) {
            self.skipped_attributes()?;
            if self.kind() == T::For {
                self.for_lifetimes()?;
            }
            self.type_()?;
            self.bounds()?;
            if !self.eat(T::Comma) {
                break;
            }
        }
        self.b.forget(mark);
        Ok(())
    }
}
