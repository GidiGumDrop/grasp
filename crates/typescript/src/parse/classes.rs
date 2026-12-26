//! Classes, interfaces and enums.

use super::*;

const MODIFIERS: &[&str] = &[
    "public",
    "private",
    "protected",
    "static",
    "abstract",
    "override",
    "readonly",
    "declare",
    "accessor",
    "async",
    "get",
    "set",
];

impl Parser<'_> {
    /// `@a @b(c)`, as many as there are.
    pub(super) fn decorators(&mut self) -> Parsed {
        while self.kind() == T::At {
            let open = self.open();
            self.bump();
            let within = Within {
                decorator: true,
                ..Within::default()
            };
            self.inside(within, |p| p.primary(true))?;
            self.close(Kind::Other, open);
        }
        Ok(())
    }

    /// `class A<T> extends b(c) implements D { .. }` begun at `open`.
    pub(super) fn class(&mut self, open: Open, declares: bool) -> Parsed {
        self.eat_word("abstract");
        self.expect(T::Class)?;
        let named = self.kind() == T::Name && self.word(0) != "implements";
        if named {
            self.leaf(Kind::Identifier);
            self.field(Field::Name);
        }
        let mark = self.b.mark();
        self.type_parameters()?;
        self.b.forget(mark);
        if self.eat(T::Extends) {
            let within = Within {
                base: true,
                ..Within::default()
            };
            self.inside(within, |p| p.primary(true))?;
            self.field(Field::Bounds);
            if self.kind() == T::Less {
                let mark = self.b.mark();
                self.type_arguments()?;
                self.b.forget(mark);
            }
        }
        if self.eat_word("implements") {
            let mark = self.b.mark();
            self.heritage(Field::Trait)?;
            if !declares {
                self.b.forget(mark);
            }
        }
        let body = self.open();
        self.expect(T::OpenBrace)?;
        self.fresh(|p| {
            while !p.eat(T::CloseBrace) {
                if !p.eat(T::Semi) {
                    p.class_member()?;
                }
            }
            Ok(())
        })?;
        self.close(Kind::Other, body);
        self.field(Field::Body);
        let kind = if declares && named {
            Kind::Class
        } else {
            Kind::ClassExpression
        };
        self.close(kind, open);
        Ok(())
    }

    /// `A, b.C<D>`: names, each marked as `field`.
    fn heritage(&mut self, field: Field) -> Parsed {
        loop {
            let open = self.open();
            if self.kind() != T::Name {
                return Err(Stuck);
            }
            self.leaf(Kind::Identifier);
            self.dotted(open)?;
            self.field(field);
            if self.kind() == T::Less {
                let mark = self.b.mark();
                self.type_arguments()?;
                self.b.forget(mark);
            }
            if !self.eat(T::Comma) {
                return Ok(());
            }
        }
    }

    /// `.a.b` after what was read since `open`.
    pub(super) fn dotted(&mut self, open: Open) -> Parsed {
        while self.eat(T::Dot) {
            self.field(Field::Value);
            if !self.kind().is_word() && self.kind() != T::Private {
                return Err(Stuck);
            }
            self.leaf(Kind::Property);
            self.field(Field::Field);
            self.close(Kind::Access, open);
        }
        Ok(())
    }

    fn class_member(&mut self) -> Parsed {
        let decorated = self.open();
        self.decorators()?;
        let open = self.open();
        if self.word(0) == "static" && self.look(1) == T::OpenBrace {
            self.bump();
            return self.block();
        }
        self.modifiers(MODIFIERS);
        self.eat(T::Star);
        if self.index_signature()? {
            return self.end_of_statement();
        }
        self.property()?;
        self.field(Field::Name);
        if !self.eat(T::Question) {
            self.eat(T::Bang);
        }
        if matches!(self.kind(), T::OpenParen | T::Less) {
            if self.method(open)? {
                return Ok(());
            }
            return self.end_of_statement();
        }
        self.annotation()?;
        self.initial()?;
        self.close(Kind::Member, decorated);
        self.end_of_statement()
    }

    /// `[a: string]: T`, if it is here.
    pub(super) fn index_signature(&mut self) -> Parsed<bool> {
        if self.kind() != T::OpenBracket || self.look(1) != T::Name || self.look(2) != T::Colon {
            return Ok(false);
        }
        self.bump();
        self.bump();
        self.bump();
        self.fresh(Self::type_)?;
        self.expect(T::CloseBracket)?;
        self.annotation()?;
        Ok(true)
    }

    /// `interface A<T> extends B, c.D { .. }`
    pub(super) fn interface(&mut self) -> Parsed {
        let open = self.open();
        self.bump();
        self.leaf(Kind::Identifier);
        self.field(Field::Name);
        let mark = self.b.mark();
        self.type_parameters()?;
        self.b.forget(mark);
        if self.eat(T::Extends) {
            self.heritage(Field::Bounds)?;
        }
        let body = self.open();
        self.type_members(true)?;
        self.close(Kind::Other, body);
        self.field(Field::Body);
        self.close(Kind::Interface, open);
        Ok(())
    }

    /// `enum A { b, c = 1 }`: nothing asks for the values.
    pub(super) fn enumeration(&mut self) -> Parsed {
        let open = self.open();
        self.eat(T::Const);
        self.expect(T::Enum)?;
        if self.kind() != T::Name {
            return Err(Stuck);
        }
        self.leaf(Kind::Identifier);
        self.field(Field::Name);
        self.expect(T::OpenBrace)?;
        self.list(T::CloseBrace, |p| {
            let one = p.open();
            let mark = p.b.mark();
            p.property()?;
            p.b.forget(mark);
            p.close(Kind::EnumMember, one);
            if p.eat(T::Assign) {
                let mark = p.b.mark();
                p.assign()?;
                p.b.forget(mark);
            }
            Ok(())
        })?;
        self.close(Kind::Enum, open);
        Ok(())
    }
}
