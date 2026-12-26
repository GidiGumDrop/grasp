//! Operands, and what follows them: members, indexes, calls.

use super::exprs::starts_operand;
use super::*;

impl Parser<'_> {
    /// An operand and all that follows it. Without `calls` it is what `new` makes: a bracket
    /// after it holds the arguments of `new`.
    pub(super) fn primary(&mut self, calls: bool) -> Parsed {
        let open = self.open();
        self.operand()?;
        loop {
            match self.kind() {
                T::Dot => self.access(open)?,
                T::QuestionDot => match self.look(1) {
                    T::OpenParen | T::Less => {
                        self.field(Field::Function);
                        self.bump();
                        if self.kind() == T::Less {
                            let mark = self.b.mark();
                            self.type_arguments()?;
                            self.b.forget(mark);
                        }
                        self.arguments()?;
                        self.close(Kind::Call, open);
                    }
                    T::OpenBracket => {
                        self.bump();
                        self.subscript(open)?;
                    }
                    _ => self.access(open)?,
                },
                T::OpenBracket if !self.within.decorator => self.subscript(open)?,
                T::OpenParen if calls => {
                    self.field(Field::Function);
                    self.arguments()?;
                    self.close(Kind::Call, open);
                }
                T::Template | T::TemplateHead => {
                    self.field(Field::Function);
                    self.template()?;
                    self.field(Field::Arguments);
                    self.close(Kind::Call, open);
                }
                T::Bang if !self.begins_line(0) => {
                    self.bump();
                    self.close(Kind::Other, open);
                }
                T::Less | T::Shift if calls && self.starts_with("<") => {
                    if !self.typed(open)? {
                        return Ok(());
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    /// `.a` or `?.a`.
    fn access(&mut self, open: Open) -> Parsed {
        self.field(Field::Value);
        self.bump();
        if !self.kind().is_word() && self.kind() != T::Private {
            return Err(Stuck);
        }
        self.leaf(Kind::Property);
        self.field(Field::Field);
        self.close(Kind::Access, open);
        Ok(())
    }

    /// `[a]`
    fn subscript(&mut self, open: Open) -> Parsed {
        self.bump();
        self.fresh(Self::expr)?;
        self.expect(T::CloseBracket)?;
        self.close(Kind::Subscript, open);
        Ok(())
    }

    /// Reads `<T>` after a value, if that is what the angle here begins: `f<T>(x)`, `f<T>`.
    fn typed(&mut self, open: Open) -> Parsed<bool> {
        self.field(Field::Function);
        let start = self.save();
        let mark = self.b.mark();
        if self.type_arguments().is_ok() {
            match self.kind() {
                T::OpenParen | T::Template | T::TemplateHead => {
                    self.b.forget(mark);
                    return Ok(true);
                }
                T::Less | T::Greater | T::Sign => {}
                k if !self.within.base && (self.begins_line(0) || !starts_operand(k)) => {
                    self.close(Kind::Other, open);
                    return Ok(true);
                }
                _ => {}
            }
        }
        self.restore(start);
        Ok(false)
    }

    /// `(a, ...b)`
    pub(super) fn arguments(&mut self) -> Parsed {
        let open = self.open();
        self.expect(T::OpenParen)?;
        self.list(T::CloseParen, Self::item)?;
        self.close(Kind::Arguments, open);
        self.field(Field::Arguments);
        Ok(())
    }

    /// `a` or `...a`
    fn item(&mut self) -> Parsed {
        let open = self.open();
        if self.eat(T::Ellipsis) {
            self.assign()?;
            self.close(Kind::Other, open);
            return Ok(());
        }
        self.assign()
    }

    fn operand(&mut self) -> Parsed {
        let open = self.open();
        match self.kind() {
            T::Name => {
                if self.word_then("async", |k| k == T::Function) {
                    self.bump();
                    return self.function(open, false);
                }
                let constant = self.word(0) == "undefined";
                self.leaf(if constant {
                    Kind::Other
                } else {
                    Kind::Identifier
                });
            }
            T::This | T::Super | T::Null | T::True | T::False | T::Private | T::Regex => {
                self.leaf(Kind::Other);
            }
            T::Number => self.leaf(Kind::Number),
            T::Str => self.leaf(Kind::Str),
            T::Times | T::Update if self.starts_with("/") => {
                self.reread(tokens::regex);
                if self.kind() != T::Regex {
                    return Err(Stuck);
                }
                self.leaf(Kind::Other);
            }
            T::Template | T::TemplateHead => self.template()?,
            T::OpenParen => {
                self.bump();
                self.fresh(Self::expr)?;
                self.expect(T::CloseParen)?;
                self.close(Kind::Parenthesized, open);
            }
            T::OpenBracket => {
                self.bump();
                self.list(T::CloseBracket, |p| match p.kind() {
                    // A hole.
                    T::Comma => Ok(()),
                    _ => p.item(),
                })?;
                self.close(Kind::Array, open);
            }
            T::OpenBrace => self.object()?,
            T::Function => self.function(open, false)?,
            T::Class => self.class(open, false)?,
            T::At => {
                self.decorators()?;
                self.class(open, false)?;
            }
            T::New => self.new_()?,
            T::Import => {
                self.leaf(Kind::ImportWord);
                // `import.meta`, `import.defer(a)`
                if self.eat(T::Dot) {
                    self.bump();
                    self.close(Kind::Other, open);
                }
            }
            T::Less if self.jsx => self.element(false)?,
            _ => return Err(Stuck),
        }
        Ok(())
    }

    /// `new a.b(c)`, `new a`, `new.target`.
    fn new_(&mut self) -> Parsed {
        let open = self.open();
        self.bump();
        if self.eat(T::Dot) {
            self.bump();
            self.close(Kind::Other, open);
            return Ok(());
        }
        grasp_syntax::deep(|| self.primary(false))?;
        self.field(Field::Function);
        if self.starts_with("<") {
            let start = self.save();
            if self.type_arguments().is_err() {
                self.restore(start);
            }
        }
        if self.kind() == T::OpenParen {
            self.arguments()?;
        }
        self.close(Kind::New, open);
        Ok(())
    }

    /// `` `a${b}c` ``: a node that holds the expressions in it.
    pub(super) fn template(&mut self) -> Parsed {
        self.template_of(Self::expr)
    }

    /// A template whose braces hold what `one` reads.
    pub(super) fn template_of(&mut self, one: fn(&mut Self) -> Parsed) -> Parsed {
        let open = self.open();
        let mut more = self.kind() == T::TemplateHead;
        self.bump();
        while more {
            self.fresh(one)?;
            if self.kind() == T::CloseBrace {
                self.reread(tokens::template_rest);
            }
            more = match self.kind() {
                T::TemplateMiddle => true,
                T::TemplateTail => false,
                _ => return Err(Stuck),
            };
            self.bump();
        }
        self.close(Kind::Template, open);
        Ok(())
    }

    /// `{a, b: c, [d]: e, f() {}, ...g}`
    fn object(&mut self) -> Parsed {
        let open = self.open();
        self.bump();
        self.list(T::CloseBrace, |p| {
            let one = p.open();
            if p.eat(T::Ellipsis) {
                return p.assign();
            }
            p.modifiers(&["async", "get", "set"]);
            p.eat(T::Star);
            let next = p.look(1);
            if p.kind() == T::Name && matches!(next, T::Comma | T::CloseBrace | T::Assign) {
                p.leaf(Kind::Identifier);
                // `{a = 1} = b`
                if p.eat(T::Assign) {
                    p.field(Field::Left);
                    p.assign()?;
                    p.field(Field::Right);
                    p.close(Kind::Assign, one);
                }
                return Ok(());
            }
            p.property()?;
            if matches!(p.kind(), T::OpenParen | T::Less) {
                p.method(one)?;
                return Ok(());
            }
            p.field(Field::Name);
            if p.eat(T::Colon) {
                p.assign()?;
                p.field(Field::Value);
            }
            p.close(Kind::Pair, one);
            Ok(())
        })?;
        self.close(Kind::Object, open);
        Ok(())
    }
}
