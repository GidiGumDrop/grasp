//! Types, parameters and results.

use super::*;

impl Parser<'_> {
    /// Whether a type can begin here.
    pub(super) fn type_starts(&self) -> bool {
        matches!(
            self.kind(),
            T::Ident
                | T::Star
                | T::OpenBracket
                | T::OpenParen
                | T::Map
                | T::Chan
                | T::Arrow
                | T::Func
                | T::Struct
                | T::Interface
                | T::Tilde
        )
    }

    pub(super) fn type_(&mut self) -> Parsed {
        grasp_syntax::deep(|| self.type_here())
    }

    fn type_here(&mut self) -> Parsed {
        let open = self.open();
        match self.kind() {
            T::Ident => return self.type_name(),
            T::Star => {
                self.bump();
                self.type_()?;
                self.close(Kind::Pointer, open);
            }
            T::OpenParen => {
                self.bump();
                self.type_()?;
                self.expect(T::CloseParen)?;
                self.close(Kind::Other, open);
            }
            T::OpenBracket => {
                self.bump();
                if !self.eat(T::Ellipsis) && self.kind() != T::CloseBracket {
                    self.with_composites(true, Self::expr)?;
                }
                self.expect(T::CloseBracket)?;
                self.type_()?;
                self.close(Kind::Other, open);
            }
            T::Map => {
                self.bump();
                self.expect(T::OpenBracket)?;
                self.type_()?;
                self.expect(T::CloseBracket)?;
                self.type_()?;
                self.close(Kind::Other, open);
            }
            T::Chan => {
                self.bump();
                self.eat(T::Arrow);
                self.type_()?;
                self.close(Kind::Other, open);
            }
            T::Arrow => {
                self.bump();
                self.expect(T::Chan)?;
                self.type_()?;
                self.close(Kind::Other, open);
            }
            T::Func => {
                self.bump();
                self.signature()?;
                self.close(Kind::Other, open);
            }
            T::Struct => self.struct_type(open)?,
            T::Interface => self.interface_type(open)?,
            _ => return Err(Stuck),
        }
        Ok(())
    }

    /// `A`, `pkg.A`, `A[B, C]`.
    fn type_name(&mut self) -> Parsed {
        let open = self.open();
        if self.peek(1) == T::Dot && self.peek(2) == T::Ident {
            self.at += 3;
            self.close(Kind::QualifiedType, open);
        } else {
            self.leaf(Kind::TypeIdentifier);
        }
        if self.kind() == T::OpenBracket && self.peek(1) != T::CloseBracket {
            self.field(Field::Type);
            self.bump();
            self.list(T::CloseBracket, Self::type_)?;
            self.close(Kind::GenericType, open);
        }
        Ok(())
    }

    /// `~A | B`, what a type parameter or an interface asks for.
    fn constraint(&mut self) -> Parsed {
        let open = self.open();
        loop {
            self.eat(T::Tilde);
            self.type_()?;
            if !self.eat(T::Or) {
                break;
            }
        }
        self.close(Kind::Other, open);
        Ok(())
    }

    fn struct_type(&mut self, open: Open) -> Parsed {
        self.bump();
        self.expect(T::OpenBrace)?;
        while !self.eat(T::CloseBrace) {
            let field = self.open();
            if !self.embedded() {
                self.names(Kind::FieldIdentifier)?;
                self.type_()?;
                self.field(Field::Type);
            }
            self.eat(T::Str);
            self.close(Kind::FieldDeclaration, field);
            self.end_of_line()?;
        }
        self.close(Kind::Struct, open);
        Ok(())
    }

    /// Reads a field that is only a type, `*pkg.A`, if that is what is here.
    fn embedded(&mut self) -> bool {
        let start = self.save();
        self.eat(T::Star);
        let read = self.kind() == T::Ident
            && matches!(
                self.peek(1),
                T::Dot | T::OpenBracket | T::Semi | T::Str | T::CloseBrace
            )
            && self.type_name().is_ok()
            && matches!(self.kind(), T::Semi | T::Str | T::CloseBrace);
        if read {
            self.field(Field::Type);
        } else {
            self.restore(start);
        }
        read
    }

    fn interface_type(&mut self, open: Open) -> Parsed {
        self.bump();
        self.expect(T::OpenBrace)?;
        while !self.eat(T::CloseBrace) {
            if self.kind() == T::Ident && self.peek(1) == T::OpenParen {
                let one = self.open();
                self.name(Kind::FieldIdentifier)?;
                self.signature()?;
                self.close(Kind::Signature, one);
            } else {
                self.constraint()?;
            }
            self.end_of_line()?;
        }
        self.close(Kind::Interface, open);
        Ok(())
    }

    /// `(a, b A) (B, error)`: parameters, and the result if there is one.
    pub(super) fn signature(&mut self) -> Parsed {
        self.parameters()?;
        self.field(Field::Parameters);
        if self.kind() == T::OpenParen {
            self.parameters()?;
            self.field(Field::Result);
        } else if self.type_starts() {
            self.type_()?;
            self.field(Field::Result);
        }
        Ok(())
    }

    /// `(a, b A, c ...B)`, or `(A, B)` without names.
    pub(super) fn parameters(&mut self) -> Parsed {
        let open = self.open();
        self.expect(T::OpenParen)?;
        let start = self.save();
        if self.named_parameters(T::CloseParen, Self::type_).is_err() {
            self.restore(start);
            self.list(T::CloseParen, |p| {
                let one = p.open();
                p.eat(T::Ellipsis);
                p.type_()?;
                p.field(Field::Type);
                p.close(Kind::Parameter, one);
                Ok(())
            })?;
        }
        self.close(Kind::Other, open);
        Ok(())
    }

    /// `a, b A, c B` up to the bracket `close`: names, and after each run of them a type.
    fn named_parameters(&mut self, close: T, type_: fn(&mut Self) -> Parsed) -> Parsed {
        while !self.eat(close) {
            let one = self.open();
            self.names(Kind::Identifier)?;
            self.eat(T::Ellipsis);
            type_(self)?;
            self.field(Field::Type);
            self.close(Kind::Parameter, one);
            if !self.eat(T::Comma) {
                return self.expect(close);
            }
        }
        Ok(())
    }

    /// `[A, B any, C ~int | D]`, if it is here and not the length of an array.
    pub(super) fn type_parameters(&mut self) -> Parsed {
        if self.kind() != T::OpenBracket || self.peek(1) != T::Ident {
            return Ok(());
        }
        let start = self.save();
        self.bump();
        let read = self.named_parameters(T::CloseBracket, Self::constraint);
        // Nothing reads them, so only where they end is kept.
        let end = if read.is_ok() { self.at } else { start.0 };
        self.restore((end, start.1));
        Ok(())
    }
}
