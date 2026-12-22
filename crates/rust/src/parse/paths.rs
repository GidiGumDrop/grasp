//! Paths, in expressions and in types, and the macros they call.

use super::*;

impl Parser<'_> {
    /// A path without type arguments, as in `use` and attributes: `a::b::c`.
    pub(super) fn simple_path(&mut self) -> Parsed {
        let open = self.open();
        if self.colons(0) {
            self.at += 2;
            self.path_name(Kind::Identifier)?;
            self.close(Kind::ScopedIdentifier, open);
        } else {
            self.path_start()?;
        }
        while self.colons(0) && self.names_path(self.peek(2)) {
            self.at += 2;
            self.field(Field::Path);
            self.path_name(Kind::Identifier)?;
            self.close(Kind::ScopedIdentifier, open);
        }
        Ok(())
    }

    fn names_path(&self, k: T) -> bool {
        matches!(k, T::Ident | T::SelfValue | T::Super | T::Crate)
    }

    fn path_start(&mut self) -> Parsed {
        let kind = match self.kind() {
            T::Ident | T::Under => Kind::Identifier,
            T::SelfValue => Kind::SelfValue,
            T::Super => Kind::Super,
            T::Crate => Kind::Crate,
            _ => return Err(Stuck),
        };
        self.leaf(kind);
        Ok(())
    }

    /// The name after `::`.
    fn path_name(&mut self, kind: Kind) -> Parsed {
        match self.kind() {
            T::Ident => self.leaf(kind),
            _ => self.path_start()?,
        }
        self.field(Field::Name);
        Ok(())
    }

    /// `<T>` or `<T as Trait>`, the start of a path. What a `<` begins otherwise is not one.
    pub(super) fn qualified(&mut self) -> Parsed {
        let open = self.open();
        self.expect(T::Lt)?;
        self.type_()?;
        self.field(Field::Type);
        if self.eat(T::As) {
            self.type_()?;
            self.field(Field::Trait);
        }
        self.expect(T::Gt)?;
        self.close(Kind::Other, open);
        if self.colons(0) { Ok(()) } else { Err(Stuck) }
    }

    /// A path in an expression or a pattern, with `::<T>` where it has type arguments.
    pub(super) fn path(&mut self) -> Parsed {
        let open = self.open();
        if self.kind() == T::Lt {
            self.qualified()?;
        } else if self.colons(0) {
            self.at += 2;
            self.path_name(Kind::Identifier)?;
            self.close(Kind::ScopedIdentifier, open);
        } else {
            self.path_start()?;
        }
        while self.colons(0) {
            self.at += 2;
            if self.kind() == T::Lt {
                self.field(Field::Function);
                self.type_arguments()?;
                self.close(Kind::GenericFunction, open);
                continue;
            }
            if self.b.last_kind() == Some(Kind::GenericFunction) {
                self.generic_type();
            }
            self.field(Field::Path);
            self.path_name(Kind::Identifier)?;
            self.close(Kind::ScopedIdentifier, open);
        }
        Ok(())
    }

    /// The `a::<T>` read last turns out to name a type.
    pub(super) fn generic_type(&mut self) {
        let name = |k| match k {
            Kind::Identifier => Kind::TypeIdentifier,
            k => k,
        };
        self.b.retag_first(Kind::GenericType, Field::Type, name);
    }

    /// The path read last turns out to name a type or variant.
    pub(super) fn type_name(&mut self) {
        match self.b.last_kind() {
            Some(Kind::Identifier) => self.b.retag(Kind::TypeIdentifier, None),
            Some(Kind::ScopedIdentifier) => self
                .b
                .retag(Kind::ScopedTypeIdentifier, Some(Kind::TypeIdentifier)),
            Some(Kind::GenericFunction) => self.generic_type(),
            _ => {}
        }
    }

    /// `!(..)` after the path that began at `open`: what the macro is given, read as
    /// expressions if it can be.
    pub(super) fn macro_call(&mut self, open: Open) -> Parsed {
        self.field(Field::Name);
        self.expect(T::Bang)?;
        let brackets = self.tok(0);
        if !brackets.kind.opens() {
            return Err(Stuck);
        }
        let close = brackets.end as usize;
        let list = self.open();
        self.bump();
        if self.at < close {
            let saved = self.save();
            let read = self.with_structs(true, |p| p.macro_arguments(close));
            if read.is_err() {
                self.restore(saved);
            }
            self.at = close + 1;
            if read.is_ok() {
                self.close(Kind::Arguments, list);
                self.field(Field::Arguments);
            }
        }
        self.at = close + 1;
        self.close(Kind::MacroCall, open);
        Ok(())
    }

    /// `a, b, c` or `a; n`, up to the token `close`.
    fn macro_arguments(&mut self, close: usize) -> Parsed {
        while self.at < close {
            self.skipped_attributes()?;
            self.expr()?;
            if self.at < close && !self.eat(T::Comma) && !self.eat(T::Semi) {
                return Err(Stuck);
            }
        }
        if self.at == close { Ok(()) } else { Err(Stuck) }
    }

    /// Attributes that nothing reads.
    pub(super) fn skipped_attributes(&mut self) -> Parsed {
        let mark = self.b.mark();
        self.attributes()?;
        self.b.forget(mark);
        Ok(())
    }

    /// `<A, 'a, 3, Item = B>`.
    pub(super) fn type_arguments(&mut self) -> Parsed {
        let open = self.open();
        self.expect(T::Lt)?;
        self.list(T::Gt, Self::type_argument)?;
        self.close(Kind::Other, open);
        self.field(Field::TypeArguments);
        Ok(())
    }

    pub(super) fn type_argument(&mut self) -> Parsed {
        let open = self.open();
        match self.kind() {
            T::Lifetime if self.peek(1) != T::Plus => self.leaf(Kind::Lifetime),
            T::OpenBrace => return self.with_structs(true, Self::block),
            T::Int | T::Float | T::Str | T::RawStr | T::Char | T::True | T::False | T::Minus => {
                return self.literal();
            }
            _ => {
                self.type_()?;
                if self.equals() {
                    self.bump();
                    self.field(Field::Name);
                    if self.kind() == T::OpenBrace || !self.type_starts() {
                        self.type_argument()?;
                    } else {
                        self.type_()?;
                    }
                    self.field(Field::Type);
                    self.close(Kind::TypeBinding, open);
                } else if self.kind() == T::Colon && !self.colons(0) {
                    self.bounds()?;
                }
            }
        }
        Ok(())
    }
}
