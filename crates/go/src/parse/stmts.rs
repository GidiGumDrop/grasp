//! Blocks and statements.

use super::*;

impl Parser<'_> {
    pub(super) fn block(&mut self) -> Parsed {
        grasp_syntax::deep(|| {
            let open = self.open();
            self.expect(T::OpenBrace)?;
            self.with_composites(true, Self::statements)?;
            self.expect(T::CloseBrace)?;
            self.close(Kind::Block, open);
            Ok(())
        })
    }

    /// Statements up to a closing brace, or the next case of a `switch`.
    fn statements(&mut self) -> Parsed {
        while !matches!(self.kind(), T::CloseBrace | T::Case | T::Default | T::Eof) {
            self.statement()?;
        }
        Ok(())
    }

    /// A statement and the end of its line.
    pub(super) fn statement(&mut self) -> Parsed {
        let open = self.open();
        match self.kind() {
            T::Semi => {}
            T::Const | T::Var | T::Type => self.declaration()?,
            T::OpenBrace => self.block()?,
            T::Return => {
                self.bump();
                if !matches!(self.kind(), T::Semi | T::CloseBrace) {
                    self.exprs()?;
                }
                self.close(Kind::Return, open);
            }
            T::Go | T::Defer => {
                self.bump();
                self.expr()?;
                self.close(Kind::Other, open);
            }
            T::Break | T::Continue | T::Goto | T::Fallthrough => {
                self.bump();
                self.eat(T::Ident);
                self.close(Kind::Other, open);
            }
            T::If => self.if_statement()?,
            T::For => self.for_statement()?,
            T::Switch => self.switch()?,
            T::Select => {
                self.bump();
                self.cases()?;
                self.close(Kind::Other, open);
            }
            T::Ident if self.peek(1) == T::Colon => {
                self.at += 2;
                // A label may stand alone at the end of a block.
                if self.kind() == T::CloseBrace {
                    return Ok(());
                }
                return self.statement();
            }
            _ => self.simple()?,
        }
        self.end_of_line()
    }

    /// An assignment, an expression, `a++` or `a <- b`.
    fn simple(&mut self) -> Parsed {
        let open = self.open();
        if self.simple_or_bare()? {
            self.close(Kind::ExpressionStatement, open);
        }
        Ok(())
    }

    /// The same, but says whether it was an expression alone and leaves that bare.
    fn simple_or_bare(&mut self) -> Parsed<bool> {
        let open = self.open();
        self.expr()?;
        match self.kind() {
            T::Step => self.bump(),
            T::Arrow => {
                self.bump();
                self.expr()?;
            }
            T::Comma | T::Assign | T::Define | T::Update => {
                while self.eat(T::Comma) {
                    self.expr()?;
                }
                self.close(Kind::ExpressionList, open);
                self.field(Field::Left);
                if !matches!(self.kind(), T::Assign | T::Define | T::Update) {
                    return Err(Stuck);
                }
                self.bump();
                // `k, v := range m`
                if self.eat(T::Range) {
                    self.expr()?;
                    self.field(Field::Right);
                    self.close(Kind::Range, open);
                    return Ok(false);
                }
                let right = self.open();
                self.exprs()?;
                let kind = match self.b.last_kind() {
                    Some(Kind::TypeSwitch) => Kind::Other,
                    _ => Kind::Assign,
                };
                self.close(Kind::ExpressionList, right);
                self.field(Field::Right);
                self.close(kind, open);
                return Ok(false);
            }
            _ => return Ok(true),
        }
        self.close(Kind::Other, open);
        Ok(false)
    }

    /// The head of an `if`, `for` or `switch`: a `{` after a name is not a literal's.
    fn head<R>(&mut self, f: impl FnOnce(&mut Self) -> Parsed<R>) -> Parsed<R> {
        self.with_composites(false, f)
    }

    fn if_statement(&mut self) -> Parsed {
        grasp_syntax::deep(|| {
            let open = self.open();
            self.bump();
            self.head(|p| {
                let first = p.open();
                let bare = p.kind() != T::Semi && p.simple_or_bare()?;
                if p.kind() == T::Semi {
                    if bare {
                        p.close(Kind::ExpressionStatement, first);
                    }
                    p.bump();
                    p.expr()?;
                } else if !bare {
                    return Err(Stuck);
                }
                p.field(Field::Condition);
                Ok(())
            })?;
            self.block()?;
            self.field(Field::Body);
            if self.eat(T::Else) {
                if self.kind() == T::If {
                    self.if_statement()?;
                } else {
                    self.block()?;
                }
                self.field(Field::Alternative);
            }
            self.close(Kind::If, open);
            Ok(())
        })
    }

    fn for_statement(&mut self) -> Parsed {
        let open = self.open();
        self.bump();
        self.head(|p| {
            if p.eat(T::Range) {
                return p.expr();
            }
            // Up to three parts, any of them left out.
            for _ in 0..3 {
                if !matches!(p.kind(), T::Semi | T::OpenBrace) {
                    p.simple_or_bare()?;
                }
                if !p.eat(T::Semi) {
                    break;
                }
            }
            Ok(())
        })?;
        self.block()?;
        self.close(Kind::Other, open);
        Ok(())
    }

    /// `switch a := b; c { .. }` and `switch a := b.(type) { .. }`.
    fn switch(&mut self) -> Parsed {
        let open = self.open();
        self.bump();
        self.head(|p| {
            for _ in 0..2 {
                if !matches!(p.kind(), T::Semi | T::OpenBrace) {
                    let part = p.open();
                    let bare = p.simple_or_bare()?;
                    if bare && p.kind() == T::Semi {
                        p.close(Kind::ExpressionStatement, part);
                    }
                }
                if !p.eat(T::Semi) {
                    break;
                }
            }
            Ok(())
        })?;
        self.cases()?;
        self.close(Kind::Other, open);
        Ok(())
    }

    /// `{ case a, b: .. default: .. }`.
    fn cases(&mut self) -> Parsed {
        self.expect(T::OpenBrace)?;
        self.with_composites(true, |p| {
            while !p.eat(T::CloseBrace) {
                let open = p.open();
                if p.eat(T::Case) {
                    p.case_head()?;
                } else {
                    p.expect(T::Default)?;
                }
                p.expect(T::Colon)?;
                grasp_syntax::deep(|| p.statements())?;
                p.close(Kind::Other, open);
            }
            Ok(())
        })
    }

    /// Values, types, or what a `select` waits for: `a, b := <-c` or `c <- a`.
    fn case_head(&mut self) -> Parsed {
        let open = self.open();
        self.exprs()?;
        if matches!(self.kind(), T::Assign | T::Define | T::Arrow) {
            self.bump();
            self.expr()?;
            self.close(Kind::Other, open);
        }
        Ok(())
    }
}
