//! Expressions, by precedence. A type is read as one wherever it can stand in its place.

use super::*;

impl Parser<'_> {
    pub(super) fn expr(&mut self) -> Parsed {
        self.binary(1)
    }

    /// `a, b`, bare.
    pub(super) fn exprs(&mut self) -> Parsed {
        self.expr()?;
        while self.eat(T::Comma) {
            self.expr()?;
        }
        Ok(())
    }

    /// `a, b` as one node.
    pub(super) fn expr_list(&mut self) -> Parsed {
        let open = self.open();
        self.exprs()?;
        self.close(Kind::ExpressionList, open);
        Ok(())
    }

    /// An expression whose operators all hold at least as tightly as `min`.
    fn binary(&mut self, min: u8) -> Parsed {
        grasp_syntax::deep(|| {
            let open = self.open();
            self.unary()?;
            loop {
                let power = match self.kind() {
                    T::OrOr => 1,
                    T::AndAnd => 2,
                    T::Compare | T::NotEqual => 3,
                    T::Sign | T::Or => 4,
                    T::Star | T::Times | T::And => 5,
                    _ => return Ok(()),
                };
                if power < min {
                    return Ok(());
                }
                let kind = match self.kind() {
                    T::NotEqual => Kind::NotEqual,
                    T::Compare => Kind::Compare,
                    _ => Kind::Binary,
                };
                self.field(Field::Left);
                self.bump();
                self.binary(power + 1)?;
                self.field(Field::Right);
                self.close(kind, open);
            }
        })
    }

    fn unary(&mut self) -> Parsed {
        let open = self.open();
        match self.kind() {
            // `<-chan T(x)` converts.
            T::Arrow if self.peek(1) == T::Chan => self.primary(),
            T::Sign | T::Bang | T::Star | T::And | T::Arrow => {
                self.bump();
                grasp_syntax::deep(|| self.unary())?;
                self.close(Kind::Other, open);
                Ok(())
            }
            _ => self.primary(),
        }
    }

    /// An operand and what follows it: fields, indexes, calls.
    fn primary(&mut self) -> Parsed {
        let open = self.open();
        // Whether what was read can name a type: `a` or `a.b`, perhaps with arguments.
        let mut names = self.kind() == T::Ident;
        self.operand()?;
        loop {
            match self.kind() {
                T::Dot => {
                    self.bump();
                    names &= self.b.last_kind() == Some(Kind::Identifier);
                    if self.kind() == T::OpenParen {
                        self.assertion(open)?;
                    } else {
                        self.field(Field::Value);
                        self.name(Kind::FieldIdentifier)?;
                        self.field(Field::Field);
                        self.close(Kind::Selector, open);
                    }
                }
                T::OpenBracket => {
                    // What a call calls; in an `Index` nothing asks.
                    self.field(Field::Function);
                    let inside = self.open();
                    let (kind, types) = self.index()?;
                    if names && types && self.kind() == T::OpenParen {
                        // `f[T](x)`
                        self.close(Kind::Other, inside);
                        self.field(Field::TypeArguments);
                        self.arguments(false)?;
                        self.close(Kind::Call, open);
                        names = false;
                    } else {
                        self.close(kind, open);
                    }
                }
                T::OpenParen => {
                    let makes = self.b.last_kind() == Some(Kind::Identifier)
                        && matches!(self.last_word(), "new" | "make");
                    self.field(Field::Function);
                    self.arguments(makes)?;
                    self.close(Kind::Call, open);
                    names = false;
                }
                T::OpenBrace if names && self.composites => {
                    self.composite(open)?;
                    names = false;
                }
                _ => return Ok(()),
            }
        }
    }

    /// What an expression begins with.
    fn operand(&mut self) -> Parsed {
        let open = self.open();
        match self.kind() {
            T::Ident => {
                let constant = matches!(self.word(0), "nil" | "true" | "false" | "iota");
                self.leaf(if constant {
                    Kind::Other
                } else {
                    Kind::Identifier
                });
            }
            T::Int => self.leaf(Kind::Int),
            T::Str => self.leaf(Kind::Str),
            T::Literal => self.leaf(Kind::Other),
            T::OpenParen => {
                self.bump();
                self.with_composites(true, Self::expr)?;
                self.expect(T::CloseParen)?;
                self.close(Kind::Parenthesized, open);
            }
            T::Func => {
                self.bump();
                self.signature()?;
                if self.kind() == T::OpenBrace {
                    self.block()?;
                    self.field(Field::Body);
                    self.close(Kind::FuncLiteral, open);
                } else {
                    self.close(Kind::Other, open);
                    self.conversion(open)?;
                }
            }
            _ => {
                self.type_()?;
                if self.kind() == T::OpenBrace {
                    self.composite(open)?;
                } else if self.kind() == T::OpenParen {
                    self.conversion(open)?;
                }
            }
        }
        Ok(())
    }

    /// `(x)` after the type begun at `open`, if it is here.
    fn conversion(&mut self, open: Open) -> Parsed {
        if self.kind() == T::OpenParen {
            self.arguments(false)?;
            self.close(Kind::Other, open);
        }
        Ok(())
    }

    /// `(T)` or `(type)`, after the dot.
    fn assertion(&mut self, open: Open) -> Parsed {
        self.bump();
        let kind = if self.eat(T::Type) {
            Kind::TypeSwitch
        } else {
            self.type_()?;
            Kind::TypeAssertion
        };
        self.expect(T::CloseParen)?;
        self.close(kind, open);
        Ok(())
    }

    /// `[i]`, `[a:b]` or `[A, B]`: the kind of node it makes with what is before it, and
    /// whether all inside can be types.
    fn index(&mut self) -> Parsed<(Kind, bool)> {
        self.bump();
        let (mut types, mut slice, mut many) = (true, false, false);
        self.with_composites(true, |p| {
            while !p.eat(T::CloseBracket) {
                if p.eat(T::Colon) {
                    slice = true;
                    continue;
                }
                p.expr()?;
                types &= p.can_be_type();
                many |= p.eat(T::Comma);
            }
            Ok(())
        })?;
        let kind = if slice || many {
            Kind::Other
        } else {
            Kind::Index
        };
        Ok((kind, types && !slice))
    }

    /// Whether what was read last can be a type.
    fn can_be_type(&self) -> bool {
        matches!(
            self.b.last_kind(),
            Some(
                Kind::Identifier
                    | Kind::Selector
                    | Kind::TypeIdentifier
                    | Kind::QualifiedType
                    | Kind::GenericType
                    | Kind::Pointer
                    | Kind::Struct
                    | Kind::Interface
                    | Kind::Other
            )
        )
    }

    /// `(a, b...)`; `new` and `make` take a type first.
    fn arguments(&mut self, makes: bool) -> Parsed {
        let open = self.open();
        self.expect(T::OpenParen)?;
        let mut first = makes;
        self.with_composites(true, |p| {
            p.list(T::CloseParen, |p| {
                let one = p.open();
                if std::mem::take(&mut first) {
                    let start = p.save();
                    if p.type_().is_ok() && matches!(p.kind(), T::Comma | T::CloseParen) {
                        return Ok(());
                    }
                    p.restore(start);
                }
                p.expr()?;
                if p.eat(T::Ellipsis) {
                    p.close(Kind::Other, one);
                }
                Ok(())
            })
        })?;
        self.close(Kind::Arguments, open);
        self.field(Field::Arguments);
        Ok(())
    }

    /// `{ .. }` after the type begun at `open`.
    fn composite(&mut self, open: Open) -> Parsed {
        self.field(Field::Type);
        self.with_composites(true, Self::literal_value)?;
        self.field(Field::Body);
        self.close(Kind::Composite, open);
        Ok(())
    }

    /// `{a, b: c, {d}}`.
    fn literal_value(&mut self) -> Parsed {
        let open = self.open();
        self.expect(T::OpenBrace)?;
        self.list(T::CloseBrace, |p| {
            let one = p.open();
            p.element()?;
            if p.kind() == T::Colon {
                p.field(Field::Left);
                p.bump();
                p.element()?;
                p.field(Field::Right);
                p.close(Kind::KeyValue, one);
            }
            Ok(())
        })?;
        self.close(Kind::Other, open);
        Ok(())
    }

    fn element(&mut self) -> Parsed {
        if self.kind() == T::OpenBrace {
            grasp_syntax::deep(|| self.literal_value())
        } else {
            self.expr()
        }
    }
}
