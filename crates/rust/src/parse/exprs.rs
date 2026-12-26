//! Expressions, by precedence.

use super::*;

/// How tightly an operator holds what is beside it.
mod power {
    pub const ASSIGN: u8 = 1;
    pub const RANGE: u8 = 2;
    pub const OR: u8 = 3;
    pub const AND: u8 = 4;
    pub const COMPARE: u8 = 5;
    pub const BIT_OR: u8 = 6;
    pub const BIT_XOR: u8 = 7;
    pub const BIT_AND: u8 = 8;
    pub const SHIFT: u8 = 9;
    pub const ADD: u8 = 10;
    pub const MULTIPLY: u8 = 11;
    pub const CAST: u8 = 12;
}

/// An operator between two expressions.
struct Operator {
    /// The node it makes.
    kind: Kind,
    tokens: usize,
    power: u8,
}

impl Parser<'_> {
    pub(super) fn expr(&mut self) -> Parsed {
        self.binary(0)
    }

    /// An expression whose operators all hold at least as tightly as `min`.
    fn binary(&mut self, min: u8) -> Parsed {
        grasp_syntax::deep(|| {
            let open = self.open();
            self.unary()?;
            self.operators(open, min)
        })
    }

    /// The operators after the expression begun at `open`, and what is right of them.
    pub(super) fn operators(&mut self, open: Open, min: u8) -> Parsed {
        while let Some(op) = self.operator() {
            if op.power < min {
                break;
            }
            self.at += op.tokens;
            self.field(Field::Left);
            match op.power {
                power::CAST => {
                    self.field(Field::Value);
                    self.one_type()?;
                    self.field(Field::Type);
                }
                power::RANGE => {
                    if self.expr_starts() {
                        self.binary(power::RANGE + 1)?;
                    }
                }
                // Assignment groups from the right.
                p => {
                    self.binary(if p == power::ASSIGN { p } else { p + 1 })?;
                    self.field(Field::Right);
                }
            }
            self.close(op.kind, open);
        }
        Ok(())
    }

    /// The operator here, if one is.
    fn operator(&self) -> Option<Operator> {
        let k = self.kind();
        let twice = self.pair(0, k, k);
        let (kind, tokens, power) = match k {
            T::As => (Kind::Cast, 1, power::CAST),
            T::Dot => (Kind::Other, self.dots()?, power::RANGE),
            T::Eq if twice => (Kind::Equality, 2, power::COMPARE),
            T::Eq if self.equals() => (Kind::Assign, 1, power::ASSIGN),
            T::Bang if self.pair(0, k, T::Eq) => (Kind::Equality, 2, power::COMPARE),
            T::And if twice => (Kind::Binary, 2, power::AND),
            T::Or if twice => (Kind::Binary, 2, power::OR),
            T::Lt | T::Gt if twice && self.pair(1, k, T::Eq) => (Kind::Update, 3, power::ASSIGN),
            T::Lt | T::Gt if twice => (Kind::Binary, 2, power::SHIFT),
            T::Lt | T::Gt if self.pair(0, k, T::Eq) => (Kind::Comparison, 2, power::COMPARE),
            T::Lt | T::Gt => (Kind::Comparison, 1, power::COMPARE),
            T::Plus | T::Minus | T::Star | T::Slash | T::Percent | T::Caret | T::And | T::Or => {
                if self.pair(0, k, T::Eq) && !self.pair(1, T::Eq, T::Eq) {
                    (Kind::Update, 2, power::ASSIGN)
                } else {
                    let power = match k {
                        T::Plus | T::Minus => power::ADD,
                        T::Star | T::Slash | T::Percent => power::MULTIPLY,
                        T::Caret => power::BIT_XOR,
                        T::And => power::BIT_AND,
                        _ => power::BIT_OR,
                    };
                    (Kind::Binary, 1, power)
                }
            }
            _ => return None,
        };
        Some(Operator {
            kind,
            tokens,
            power,
        })
    }

    /// Whether an expression can begin here: what follows `return`, `break` or `..` is theirs.
    fn expr_starts(&self) -> bool {
        match self.kind() {
            T::OpenBrace => self.structs,
            T::Dot => self.dots().is_some(),
            T::Colon => self.colons(0),
            T::Ident
            | T::Under
            | T::Lifetime
            | T::Int
            | T::Float
            | T::Str
            | T::RawStr
            | T::Char
            | T::Break
            | T::Const
            | T::Continue
            | T::Crate
            | T::False
            | T::For
            | T::If
            | T::Let
            | T::Loop
            | T::Match
            | T::Move
            | T::Return
            | T::SelfValue
            | T::Static
            | T::Super
            | T::True
            | T::Unsafe
            | T::While
            | T::OpenParen
            | T::OpenBracket
            | T::Minus
            | T::Star
            | T::Bang
            | T::And
            | T::Or
            | T::Lt
            | T::Pound => true,
            _ => false,
        }
    }

    /// Prefix operators and what they apply to.
    fn unary(&mut self) -> Parsed {
        let open = self.open();
        match self.kind() {
            T::Minus | T::Star | T::Bang => {
                self.bump();
                self.operand()?;
                self.close(Kind::Other, open);
            }
            T::And => {
                self.bump();
                let raw = self.word(0) == "raw" && matches!(self.peek(1), T::Const | T::Mut);
                if raw {
                    self.at += 2;
                } else {
                    self.eat(T::Mut);
                }
                self.operand()?;
                self.close(Kind::ReferenceExpression, open);
            }
            T::Dot => {
                self.at += self.dots().ok_or(Stuck)?;
                if self.expr_starts() {
                    self.binary(power::RANGE + 1)?;
                }
                self.close(Kind::Other, open);
            }
            T::Return => self.leaves(Kind::Return)?,
            T::Break => {
                self.bump();
                self.label_name();
                if self.expr_starts() {
                    self.expr()?;
                }
                self.close(Kind::Other, open);
            }
            T::Continue => {
                self.bump();
                self.label_name();
                self.close(Kind::Other, open);
            }
            T::Let => {
                self.bump();
                self.pattern()?;
                self.field(Field::Pattern);
                self.expect(T::Eq)?;
                self.binary(power::COMPARE)?;
                self.field(Field::Value);
                self.close(Kind::LetCondition, open);
            }
            T::Pound => {
                self.skipped_attributes()?;
                self.unary()?;
            }
            T::Ident if matches!(self.word(0), "yield" | "become") && self.applies(1) => {
                self.leaves(Kind::Other)?;
            }
            _ => {
                self.primary()?;
                self.postfix(open)?;
            }
        }
        Ok(())
    }

    fn operand(&mut self) -> Parsed {
        grasp_syntax::deep(|| self.unary())
    }

    /// `return x`, `yield x`, or either without `x`.
    fn leaves(&mut self, kind: Kind) -> Parsed {
        let open = self.open();
        self.bump();
        if self.expr_starts() {
            self.expr()?;
        }
        self.close(kind, open);
        Ok(())
    }

    /// Whether the word before the token `ahead` is used as a keyword that takes a value.
    fn applies(&self, ahead: usize) -> bool {
        matches!(
            self.peek(ahead),
            T::Ident | T::Int | T::Str | T::SelfValue | T::Semi | T::CloseBrace | T::Match | T::If
        )
    }

    /// The `'a` of `break 'a`, a name nothing resolves.
    fn label_name(&mut self) {
        if self.kind() == T::Lifetime {
            self.bump();
        }
    }

    /// Calls, fields, indexes, `?` and `.await` after the expression begun at `open`.
    pub(super) fn postfix(&mut self, open: Open) -> Parsed {
        loop {
            match self.kind() {
                T::Question => {
                    self.bump();
                    self.close(Kind::Try, open);
                }
                T::OpenParen => {
                    self.field(Field::Function);
                    self.arguments()?;
                    self.close(Kind::Call, open);
                }
                T::OpenBracket => {
                    self.bump();
                    self.with_structs(true, Self::expr)?;
                    self.expect(T::CloseBracket)?;
                    self.close(Kind::Index, open);
                }
                T::Dot if self.dots().is_none() => {
                    self.bump();
                    self.member(open)?;
                }
                _ => return Ok(()),
            }
        }
    }

    /// What follows the dot: a field, a method, `await`.
    fn member(&mut self, open: Open) -> Parsed {
        if self.word(0) == "await" {
            self.bump();
            self.close(Kind::Await, open);
            return Ok(());
        }
        // `x.match { .. }` and the like are not Rust yet.
        if !matches!(self.kind(), T::Ident | T::Int) {
            return Err(Stuck);
        }
        self.field(Field::Value);
        self.leaf(Kind::FieldIdentifier);
        self.field(Field::Field);
        self.close(Kind::FieldExpression, open);
        if self.colons(0) {
            self.at += 2;
            self.field(Field::Function);
            self.type_arguments()?;
            self.close(Kind::GenericFunction, open);
        }
        Ok(())
    }

    fn arguments(&mut self) -> Parsed {
        let open = self.open();
        self.expect(T::OpenParen)?;
        self.with_structs(true, |p| p.list(T::CloseParen, Self::expr))?;
        self.close(Kind::Arguments, open);
        self.field(Field::Arguments);
        Ok(())
    }

    /// A string, number, character or boolean, a number's sign included.
    pub(super) fn literal(&mut self) -> Parsed {
        let kind = match self.kind() {
            T::Str => Kind::Str,
            T::RawStr => Kind::RawStr,
            T::Int => Kind::Integer,
            T::True | T::False => Kind::Boolean,
            T::Float | T::Char => Kind::Literal,
            T::Minus if matches!(self.peek(1), T::Int | T::Float) => {
                let open = self.open();
                self.at += 2;
                self.close(Kind::Literal, open);
                return Ok(());
            }
            _ => return Err(Stuck),
        };
        self.leaf(kind);
        Ok(())
    }

    /// An expression that no operator joins.
    fn primary(&mut self) -> Parsed {
        let open = self.open();
        match self.kind() {
            T::OpenParen => self.parenthesized(open),
            T::OpenBracket => {
                self.bump();
                self.with_structs(true, |p| {
                    while !p.eat(T::CloseBracket) {
                        p.expr()?;
                        if !p.eat(T::Comma) && !p.eat(T::Semi) {
                            p.expect(T::CloseBracket)?;
                            break;
                        }
                    }
                    Ok(())
                })?;
                self.close(Kind::Array, open);
                Ok(())
            }
            _ if self.block_like() => self.with_structs(true, Self::block_expr),
            T::Or | T::Move | T::Static | T::For | T::Const => self.closure(),
            T::Ident if self.word(0) == "async" && self.starts_closure(1) => self.closure(),
            T::Ident | T::Under | T::SelfValue | T::Super | T::Crate | T::Colon | T::Lt => {
                self.path_expr(open)
            }
            _ => self.literal(),
        }
    }

    pub(super) fn starts_closure(&self, ahead: usize) -> bool {
        matches!(self.peek(ahead), T::Or | T::Move)
    }

    /// `()`, `(a)` or `(a, b)`.
    fn parenthesized(&mut self, open: Open) -> Parsed {
        self.bump();
        if self.eat(T::CloseParen) {
            self.close(Kind::Unit, open);
            return Ok(());
        }
        let kind = self.with_structs(true, |p| {
            p.expr()?;
            if p.eat(T::CloseParen) {
                return Ok(Kind::Parenthesized);
            }
            p.expect(T::Comma)?;
            p.list(T::CloseParen, Self::expr)?;
            Ok(Kind::Tuple)
        })?;
        self.close(kind, open);
        Ok(())
    }

    /// A path, the macro it calls, or the struct it makes.
    fn path_expr(&mut self, open: Open) -> Parsed {
        self.path()?;
        if self.kind() == T::Bang && self.peek(1).opens() {
            return self.macro_call(open);
        }
        if self.kind() == T::OpenBrace && self.structs {
            self.type_name();
            self.field(Field::Name);
            let body = self.open();
            self.bump();
            self.list(T::CloseBrace, Self::initializer)?;
            self.close(Kind::Other, body);
            self.field(Field::Body);
            self.close(Kind::StructExpression, open);
        }
        Ok(())
    }

    /// `a: x`, `a`, `..base` or `..`, inside a struct expression.
    fn initializer(&mut self) -> Parsed {
        self.skipped_attributes()?;
        let open = self.open();
        let kind = if let Some(n) = self.dots() {
            self.at += n;
            if self.kind() != T::CloseBrace {
                self.expr()?;
            }
            Kind::BaseInitializer
        } else if self.peek(1) == T::Colon && matches!(self.kind(), T::Ident | T::Int) {
            self.leaf(Kind::FieldIdentifier);
            self.field(Field::Field);
            self.bump();
            self.expr()?;
            self.field(Field::Value);
            Kind::FieldInitializer
        } else {
            self.name(Kind::Identifier)?;
            Kind::ShorthandInitializer
        };
        self.close(kind, open);
        Ok(())
    }

    /// `for<'a> static async move |a, b: B| -> C { .. }`.
    fn closure(&mut self) -> Parsed {
        let open = self.open();
        if self.kind() == T::For {
            self.for_lifetimes()?;
        }
        self.eat(T::Const);
        self.eat(T::Static);
        self.eat_word("async");
        self.eat(T::Move);
        let parameters = self.open();
        self.expect(T::Or)?;
        while !self.eat(T::Or) {
            self.closure_parameter()?;
            if !self.eat(T::Comma) {
                self.expect(T::Or)?;
                break;
            }
        }
        self.close(Kind::Other, parameters);
        self.field(Field::Parameters);
        if self.arrow() {
            self.return_type()?;
            self.with_structs(true, Self::block)?;
        } else {
            self.expr()?;
        }
        self.field(Field::Body);
        self.close(Kind::Closure, open);
        Ok(())
    }

    fn closure_parameter(&mut self) -> Parsed {
        self.skipped_attributes()?;
        let open = self.open();
        let mark = self.save();
        // `|mut a: A|` is a parameter of its own, as a function's is.
        let mutable = self.eat(T::Mut);
        self.one_pattern()?;
        if self.eat(T::Colon) {
            self.field(Field::Pattern);
            self.type_()?;
            self.field(Field::Type);
            self.close(Kind::Parameter, open);
        } else if mutable {
            self.restore(mark);
            self.one_pattern()?;
        }
        Ok(())
    }
}
