//! What functions of every sort share, and the names that parameters and variables bind.

use super::*;

impl Parser<'_> {
    /// `function a() { .. }` begun at `open`, with an `async` before it read.
    pub(super) fn function(&mut self, open: Open, declares: bool) -> Parsed {
        self.expect(T::Function)?;
        self.eat(T::Star);
        let named = self.kind() == T::Name;
        if named {
            self.leaf(Kind::Identifier);
            self.field(Field::Name);
        }
        self.signature()?;
        if self.kind() != T::OpenBrace {
            // Only what it looks like: an overload, or one declared to be elsewhere.
            self.end_of_statement()?;
            let kind = if named { Kind::Signature } else { Kind::Other };
            self.close(kind, open);
            return Ok(());
        }
        self.block()?;
        self.field(Field::Body);
        let kind = if declares && named {
            Kind::Function
        } else {
            Kind::FunctionExpression
        };
        self.close(kind, open);
        Ok(())
    }

    /// The rest of a method begun at `open`, after its name; whether it has a body.
    pub(super) fn method(&mut self, open: Open) -> Parsed<bool> {
        self.field(Field::Name);
        self.signature()?;
        let body = self.kind() == T::OpenBrace;
        if body {
            self.block()?;
            self.field(Field::Body);
        }
        let kind = if body { Kind::Method } else { Kind::Signature };
        self.close(kind, open);
        Ok(body)
    }

    /// `<T>(a, b): c`; whether it says what it gives.
    pub(super) fn signature(&mut self) -> Parsed<bool> {
        self.type_parameters()?;
        self.parameters()?;
        let result = self.eat(T::Colon);
        if result {
            self.result()?;
        }
        Ok(result)
    }

    /// The type of what a function gives.
    pub(super) fn result(&mut self) -> Parsed {
        let open = self.open();
        self.fresh(Self::type_or_test)?;
        self.close(Kind::Type, open);
        self.field(Field::Result);
        Ok(())
    }

    /// `(a: A, b?: B, c = d, ...e)`
    pub(super) fn parameters(&mut self) -> Parsed {
        let open = self.open();
        self.expect(T::OpenParen)?;
        self.list(T::CloseParen, |p| {
            let one = p.open();
            p.decorators()?;
            p.modifiers(&["public", "private", "protected", "readonly", "override"]);
            let name = p.open();
            let rest = p.eat(T::Ellipsis);
            if p.kind() == T::This {
                p.leaf(Kind::Identifier);
            } else {
                p.binding()?;
            }
            if rest {
                p.close(Kind::Other, name);
            }
            p.field(Field::Name);
            let kind = if p.eat(T::Question) {
                Kind::OptionalParameter
            } else {
                Kind::Parameter
            };
            p.annotation()?;
            p.initial()?;
            p.close(kind, one);
            Ok(())
        })?;
        self.close(Kind::Parameters, open);
        self.field(Field::Parameters);
        Ok(())
    }

    /// `: T`, if it is here.
    pub(super) fn annotation(&mut self) -> Parsed {
        if self.eat(T::Colon) {
            self.type_node()?;
        }
        Ok(())
    }

    /// A type that is a node.
    pub(super) fn type_node(&mut self) -> Parsed {
        let open = self.open();
        self.type_()?;
        self.close(Kind::Type, open);
        self.field(Field::Type);
        Ok(())
    }

    /// `= a`, if it is here.
    pub(super) fn initial(&mut self) -> Parsed {
        if self.eat(T::Assign) {
            self.assign()?;
            self.field(Field::Value);
        }
        Ok(())
    }

    /// `a`, `{a, b: c = 1}` or `[a, , ...b]`: a node of the names it binds.
    pub(super) fn binding(&mut self) -> Parsed {
        let open = self.open();
        match self.kind() {
            T::Name => {
                self.leaf(Kind::Identifier);
                return Ok(());
            }
            T::OpenBrace => {
                self.bump();
                self.list(T::CloseBrace, |p| {
                    if !p.eat(T::Ellipsis) {
                        if p.kind() == T::Name && p.look(1) != T::Colon {
                            p.leaf(Kind::Identifier);
                            return p.initial();
                        }
                        p.property()?;
                        if !p.eat(T::Colon) {
                            return Err(Stuck);
                        }
                    }
                    p.part()
                })?;
            }
            T::OpenBracket => {
                self.bump();
                self.list(T::CloseBracket, |p| {
                    p.eat(T::Ellipsis);
                    if p.kind() == T::Comma || p.kind() == T::CloseBracket {
                        return Ok(());
                    }
                    p.part()
                })?;
            }
            _ => return Err(Stuck),
        }
        self.close(Kind::Other, open);
        Ok(())
    }

    fn part(&mut self) -> Parsed {
        grasp_syntax::deep(|| self.binding())?;
        self.initial()
    }
}
