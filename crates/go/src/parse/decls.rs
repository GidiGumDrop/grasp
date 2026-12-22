//! What a file declares.

use super::*;

impl Parser<'_> {
    /// A declaration at the top of a file, or a statement, as in a fragment.
    pub(super) fn top_level(&mut self) -> Parsed {
        match self.kind() {
            T::Package => {
                self.bump();
                self.expect(T::Ident)?;
            }
            T::Import => {
                self.bump();
                self.group(Self::import)?;
            }
            T::Func if matches!(self.peek(1), T::Ident | T::OpenParen) => self.function()?,
            _ => return self.statement(),
        }
        self.end_of_line()
    }

    /// `const`, `var` or `type`.
    pub(super) fn declaration(&mut self) -> Parsed {
        let kind = self.kind();
        self.bump();
        self.group(|p| match kind {
            T::Const => p.value_spec(Kind::ConstSpec),
            T::Var => p.value_spec(Kind::VarSpec),
            _ => p.type_spec(),
        })
    }

    /// One of `spec`, or several between parentheses.
    fn group(&mut self, spec: impl Fn(&mut Self) -> Parsed) -> Parsed {
        if !self.eat(T::OpenParen) {
            return spec(self);
        }
        while !self.eat(T::CloseParen) {
            spec(self)?;
            self.end_of_line()?;
        }
        Ok(())
    }

    /// `name "path"`, `. "path"` or `"path"`.
    fn import(&mut self) -> Parsed {
        let open = self.open();
        if matches!(self.kind(), T::Ident | T::Dot) {
            self.leaf(Kind::Identifier);
            self.field(Field::Name);
        }
        if self.kind() != T::Str {
            return Err(Stuck);
        }
        self.leaf(Kind::Str);
        self.field(Field::Path);
        self.close(Kind::Import, open);
        Ok(())
    }

    /// `a, b T = x, y`.
    fn value_spec(&mut self, kind: Kind) -> Parsed {
        let open = self.open();
        self.names(Kind::Identifier)?;
        if self.type_starts() {
            self.type_()?;
            self.field(Field::Type);
        }
        if self.eat(T::Assign) {
            self.expr_list()?;
            self.field(Field::Value);
        }
        self.close(kind, open);
        Ok(())
    }

    /// `A[B any] = C`.
    fn type_spec(&mut self) -> Parsed {
        let open = self.open();
        self.name(Kind::TypeIdentifier)?;
        self.type_parameters()?;
        self.eat(T::Assign);
        self.type_()?;
        self.field(Field::Type);
        self.close(Kind::TypeSpec, open);
        Ok(())
    }

    /// `func (r *T) name[A any](b B) C { .. }`.
    fn function(&mut self) -> Parsed {
        let open = self.open();
        self.bump();
        let kind = if self.kind() == T::OpenParen {
            self.parameters()?;
            self.field(Field::Left);
            Kind::Method
        } else {
            Kind::Function
        };
        self.name(Kind::Identifier)?;
        self.type_parameters()?;
        self.signature()?;
        if self.kind() == T::OpenBrace {
            self.block()?;
            self.field(Field::Body);
        }
        self.close(kind, open);
        Ok(())
    }
}
