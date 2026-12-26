//! Statements and declarations.

use super::*;

impl Parser<'_> {
    pub(super) fn statement(&mut self) -> Parsed {
        grasp_syntax::deep(|| self.statement_here())
    }

    fn statement_here(&mut self) -> Parsed {
        let open = self.open();
        match self.kind() {
            T::Semi => {
                self.bump();
                Ok(())
            }
            T::OpenBrace => self.block(),
            T::Const if self.look(1) == T::Enum => self.enumeration(),
            T::Var | T::Const => self.variables(),
            T::Name => self.named_statement(),
            T::Function => self.function(open, true),
            T::Class => self.class(open, true),
            T::Enum => self.enumeration(),
            T::At => {
                self.decorators()?;
                if self.kind() == T::Export {
                    self.export(open)
                } else {
                    self.class(open, true)
                }
            }
            T::Import if !matches!(self.look(1), T::OpenParen | T::Dot) => self.import(open),
            T::Export => self.export(open),
            T::If => {
                self.bump();
                self.condition()?;
                self.statement()?;
                if self.eat(T::Else) {
                    self.statement()?;
                }
                self.close(Kind::Other, open);
                Ok(())
            }
            T::While | T::With => {
                self.bump();
                self.condition()?;
                self.statement()?;
                self.close(Kind::Other, open);
                Ok(())
            }
            T::Do => {
                self.bump();
                self.statement()?;
                self.expect(T::While)?;
                self.condition()?;
                self.eat(T::Semi);
                self.close(Kind::Other, open);
                Ok(())
            }
            T::For => self.for_(open),
            T::Switch => self.switch(open),
            T::Try => self.try_(open),
            T::Return | T::Throw => {
                let kind = match self.kind() {
                    T::Return => Kind::Return,
                    _ => Kind::Throw,
                };
                self.bump();
                let ends = matches!(self.kind(), T::Semi | T::CloseBrace | T::Eof);
                if !ends && !self.begins_line(0) {
                    self.expr()?;
                }
                self.end_of_statement()?;
                self.close(kind, open);
                Ok(())
            }
            T::Break | T::Continue | T::Debugger => {
                self.bump();
                if self.kind() == T::Name && !self.begins_line(0) {
                    self.bump();
                }
                self.end_of_statement()?;
                self.close(Kind::Other, open);
                Ok(())
            }
            _ => self.expression_statement(),
        }
    }

    fn expression_statement(&mut self) -> Parsed {
        let open = self.open();
        self.expr()?;
        self.end_of_statement()?;
        self.close(Kind::ExpressionStatement, open);
        Ok(())
    }

    /// A statement that begins with a name, or with a word that is a name elsewhere.
    fn named_statement(&mut self) -> Parsed {
        let open = self.open();
        let next = self.look(1);
        if next == T::Colon {
            self.bump();
            self.bump();
            return self.statement();
        }
        // `type` and its like stand before something on the same line, but for `let`.
        let same_line = !self.begins_line(1);
        match self.word(0) {
            "let" if matches!(next, T::Name | T::OpenBrace | T::OpenBracket) => self.variables(),
            "using" if next == T::Name && same_line => self.variables(),
            "await" if next == T::Name && self.word(1) == "using" && self.look(2) == T::Name => {
                self.bump();
                self.variables()
            }
            "async" if next == T::Function && same_line => {
                self.bump();
                self.function(open, true)
            }
            "abstract" if next == T::Class => self.class(open, true),
            "type" if next == T::Name && same_line => self.alias(),
            "interface" if next == T::Name && same_line => self.interface(),
            "namespace" if next == T::Name && same_line => self.namespace(),
            "module" if matches!(next, T::Name | T::Str) && same_line => self.namespace(),
            "global" if next == T::OpenBrace => {
                self.bump();
                self.block()
            }
            "declare" if next.is_word() && same_line && !matches!(next, T::In | T::Instanceof) => {
                self.bump();
                self.statement()?;
                self.close(Kind::Other, open);
                Ok(())
            }
            _ => self.expression_statement(),
        }
    }

    /// `type A<T> = B`
    fn alias(&mut self) -> Parsed {
        let open = self.open();
        self.bump();
        self.leaf(Kind::Identifier);
        self.field(Field::Name);
        let mark = self.b.mark();
        self.type_parameters()?;
        self.b.forget(mark);
        self.expect(T::Assign)?;
        self.type_node()?;
        self.end_of_statement()?;
        self.close(Kind::TypeAlias, open);
        Ok(())
    }

    /// `namespace a.b { .. }`, `module "a" { .. }`, `global { .. }`.
    fn namespace(&mut self) -> Parsed {
        let open = self.open();
        self.bump();
        // What a file that is no module declares of another keeps its names.
        let kind = match self.kind() {
            T::Name => Kind::Space,
            _ => Kind::Other,
        };
        while matches!(self.kind(), T::Name | T::Str | T::Dot) {
            if self.kind() == T::Name {
                self.leaf(Kind::Identifier);
                self.field(Field::Name);
            } else {
                self.bump();
            }
        }
        if self.kind() == T::OpenBrace {
            self.block()?;
            self.field(Field::Body);
        } else {
            self.end_of_statement()?;
        }
        self.close(kind, open);
        Ok(())
    }

    /// `(a)`
    fn condition(&mut self) -> Parsed {
        self.expect(T::OpenParen)?;
        self.fresh(Self::expr)?;
        self.expect(T::CloseParen)
    }

    /// `const a = 1, b = 2;`
    fn variables(&mut self) -> Parsed {
        self.bump();
        let open = self.open();
        self.binding()?;
        self.variables_after(open)?;
        self.end_of_statement()
    }

    /// The rest of a list of variables, the first one's name read since `open`.
    fn variables_after(&mut self, mut open: Open) -> Parsed {
        loop {
            self.field(Field::Name);
            if !self.begins_line(0) {
                self.eat(T::Bang);
            }
            self.annotation()?;
            self.initial()?;
            self.close(Kind::Variable, open);
            if !self.eat(T::Comma) {
                return Ok(());
            }
            open = self.open();
            self.binding()?;
        }
    }

    fn for_(&mut self, open: Open) -> Parsed {
        self.bump();
        self.eat_word("await");
        self.expect(T::OpenParen)?;
        let head = Within {
            head: true,
            ..Within::default()
        };
        self.inside(head, Self::for_first)?;
        let mut kind = Kind::ForEach;
        if self.kind() == T::In || self.word(0) == "of" {
            self.field(Field::Left);
            let of = self.kind() != T::In;
            self.bump();
            match of {
                true => self.fresh(Self::assign)?,
                false => self.fresh(Self::expr)?,
            }
            self.field(Field::Right);
        } else {
            kind = Kind::Other;
            self.expect(T::Semi)?;
            if self.kind() != T::Semi {
                self.fresh(Self::expr)?;
            }
            self.expect(T::Semi)?;
            if self.kind() != T::CloseParen {
                self.fresh(Self::expr)?;
            }
        }
        self.expect(T::CloseParen)?;
        self.statement()?;
        self.close(kind, open);
        Ok(())
    }

    /// What a `for` begins with: variables, a value, or nothing.
    fn for_first(&mut self) -> Parsed {
        let awaits = self.word(0) == "await" && self.look(1) == T::Name && self.word(1) == "using";
        if awaits {
            self.bump();
        }
        let declares = match self.word(0) {
            "let" => matches!(self.look(1), T::Name | T::OpenBrace | T::OpenBracket),
            // `for (using of x)` goes through `x`; `for (using of = x;;)` has a variable `of`.
            "using" => {
                self.look(1) == T::Name
                    && (awaits || self.word(1) != "of" || self.look(2) == T::Assign)
            }
            _ => matches!(self.kind(), T::Var | T::Const),
        };
        if !declares {
            return if self.kind() == T::Semi {
                Ok(())
            } else {
                self.expr()
            };
        }
        self.bump();
        let open = self.open();
        self.binding()?;
        if self.kind() == T::In || self.word(0) == "of" {
            return Ok(());
        }
        self.variables_after(open)
    }

    fn switch(&mut self, open: Open) -> Parsed {
        self.bump();
        self.condition()?;
        self.expect(T::OpenBrace)?;
        self.fresh(|p| {
            while !p.eat(T::CloseBrace) {
                if p.eat(T::Case) {
                    p.expr()?;
                    p.expect(T::Colon)?;
                } else if p.eat(T::Default) {
                    p.expect(T::Colon)?;
                } else {
                    p.statement()?;
                }
            }
            Ok(())
        })?;
        self.close(Kind::Other, open);
        Ok(())
    }

    fn try_(&mut self, open: Open) -> Parsed {
        self.bump();
        self.block()?;
        let clause = self.open();
        if self.eat(T::Catch) {
            if self.eat(T::OpenParen) {
                self.binding()?;
                self.annotation()?;
                self.expect(T::CloseParen)?;
            }
            self.block()?;
            self.field(Field::Body);
            self.close(Kind::Catch, clause);
        }
        if self.eat(T::Finally) {
            self.block()?;
        }
        self.close(Kind::Other, open);
        Ok(())
    }
}
