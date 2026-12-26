//! Blocks, statements, and the expressions that end with a block.

use super::*;

impl Parser<'_> {
    /// `{ .. }`: statements, and perhaps the expression that is its value.
    pub(super) fn block(&mut self) -> Parsed {
        grasp_syntax::deep(|| {
            let open = self.open();
            self.expect(T::OpenBrace)?;
            self.with_structs(true, |p| {
                while !p.eat(T::CloseBrace) {
                    p.statement()?;
                }
                Ok(())
            })?;
            self.close(Kind::Block, open);
            Ok(())
        })
    }

    fn statement(&mut self) -> Parsed {
        let open = self.open();
        match self.kind() {
            T::Semi => self.leaf(Kind::EmptyStatement),
            T::Pound => self.attribute()?,
            T::Let => self.let_statement()?,
            T::Super if self.peek(1) == T::Let => self.let_statement()?,
            _ if self.item_starts() => self.item()?,
            _ => {
                let ended = self.statement_expr()?;
                // The block's value stands bare, and so does `name! { .. }`.
                if self.kind() == T::CloseBrace {
                    return Ok(());
                }
                if ended == Some(Kind::Block) || self.eat(T::Semi) {
                    self.close(Kind::ExpressionStatement, open);
                } else if ended != Some(Kind::MacroCall) {
                    return Err(Stuck);
                }
            }
        }
        Ok(())
    }

    /// An expression where a statement may be: one that ends with a block, or a macro with
    /// braces, ends there unless a `.` or `?` goes on. `Some` says it did, and which it was.
    pub(super) fn statement_expr(&mut self) -> Parsed<Option<Kind>> {
        let open = self.open();
        let ended = if self.block_like() {
            self.block_expr()?;
            Some(Kind::Block)
        } else if self.brace_macro() {
            self.path()?;
            self.macro_call(open)?;
            Some(Kind::MacroCall)
        } else {
            self.expr()?;
            return Ok(None);
        };
        let goes_on = self.kind() == T::Question || self.kind() == T::Dot && self.dots().is_none();
        if !goes_on {
            return Ok(ended);
        }
        self.postfix(open)?;
        self.operators(open, 0)?;
        Ok(None)
    }

    /// Whether `name!{` begins here.
    fn brace_macro(&self) -> bool {
        let mut i = 0;
        while matches!(self.peek(i), T::Ident | T::Crate | T::SelfValue | T::Super) {
            if self.colons(i + 1) {
                i += 3;
            } else {
                return self.peek(i + 1) == T::Bang && self.peek(i + 2) == T::OpenBrace;
            }
        }
        false
    }

    /// `let P: T = x else { .. };`
    fn let_statement(&mut self) -> Parsed {
        let open = self.open();
        self.eat(T::Super);
        self.bump();
        if self.kind() == T::Mut && self.peek(1) == T::Ident {
            self.bump();
        }
        self.pattern()?;
        self.field(Field::Pattern);
        if self.eat(T::Colon) {
            self.type_()?;
            self.field(Field::Type);
        }
        if self.eat(T::Eq) {
            self.expr()?;
            self.field(Field::Value);
        }
        if self.eat(T::Else) {
            self.block()?;
            self.field(Field::Alternative);
        }
        self.expect(T::Semi)?;
        self.close(Kind::Let, open);
        Ok(())
    }

    /// Whether an expression that ends with a block begins here.
    pub(super) fn block_like(&self) -> bool {
        let brace = |ahead| self.peek(ahead) == T::OpenBrace;
        match self.kind() {
            T::OpenBrace | T::If | T::Match | T::While | T::Loop => true,
            T::For => self.peek(1) != T::Lt || self.peek(2) != T::Lifetime,
            T::Unsafe | T::Const => brace(1),
            T::Lifetime => self.peek(1) == T::Colon,
            T::Ident => match self.word(0) {
                "async" => brace(1) || self.peek(1) == T::Move && brace(2),
                "try" | "gen" => self.structs && (brace(1) || self.peek(1) == T::Move && brace(2)),
                _ => false,
            },
            _ => false,
        }
    }

    pub(super) fn block_expr(&mut self) -> Parsed {
        let open = self.open();
        if self.kind() == T::Lifetime {
            self.at += 2;
        }
        match self.kind() {
            T::OpenBrace => return self.block(),
            T::If => return self.if_expr(),
            T::Match => return self.match_expr(),
            T::While => {
                self.bump();
                self.condition()?;
                self.block()?;
                self.close(Kind::Loop, open);
            }
            T::Loop => {
                self.bump();
                self.block()?;
                self.close(Kind::Loop, open);
            }
            T::For => {
                self.bump();
                self.pattern()?;
                self.field(Field::Pattern);
                self.expect(T::In)?;
                self.condition()?;
                self.field(Field::Value);
                self.block()?;
                self.field(Field::Body);
                self.close(Kind::For, open);
            }
            T::Unsafe => {
                self.bump();
                self.block()?;
                self.close(Kind::UnsafeBlock, open);
            }
            T::Const | T::Ident => {
                self.bump();
                self.eat(T::Move);
                self.block()?;
                self.close(Kind::Other, open);
            }
            _ => return Err(Stuck),
        }
        Ok(())
    }

    /// The head of an `if`, `while`, `match` or `for`: a `{` after a name is not a struct's.
    fn condition(&mut self) -> Parsed {
        self.with_structs(false, Self::expr)
    }

    fn if_expr(&mut self) -> Parsed {
        grasp_syntax::deep(|| {
            let open = self.open();
            self.expect(T::If)?;
            self.condition()?;
            self.field(Field::Condition);
            self.block()?;
            self.field(Field::Body);
            if self.eat(T::Else) {
                if self.kind() == T::If {
                    self.if_expr()?;
                } else {
                    self.block()?;
                }
                self.field(Field::Alternative);
            }
            self.close(Kind::If, open);
            Ok(())
        })
    }

    fn match_expr(&mut self) -> Parsed {
        let open = self.open();
        self.bump();
        self.condition()?;
        self.field(Field::Value);
        self.expect(T::OpenBrace)?;
        self.with_structs(true, |p| {
            while !p.eat(T::CloseBrace) {
                p.match_arm()?;
            }
            Ok(())
        })?;
        self.close(Kind::Match, open);
        Ok(())
    }

    /// `A | B if c => x,`
    fn match_arm(&mut self) -> Parsed {
        self.skipped_attributes()?;
        let open = self.open();
        self.pattern()?;
        if self.eat(T::If) {
            self.expr()?;
            self.field(Field::Condition);
        }
        self.close(Kind::MatchPattern, open);
        self.field(Field::Pattern);
        if !self.pair(0, T::Eq, T::Gt) {
            return Err(Stuck);
        }
        self.at += 2;
        let ended = self.statement_expr()?;
        self.field(Field::Value);
        let comma = self.eat(T::Comma);
        if !comma && ended != Some(Kind::Block) && self.kind() != T::CloseBrace {
            return Err(Stuck);
        }
        self.close(Kind::MatchArm, open);
        Ok(())
    }
}
