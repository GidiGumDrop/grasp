//! Types. They leave few nodes: each `any`, the members in `typeof a.b`, and what else the
//! extractor would visit.

use super::*;

impl Parser<'_> {
    pub(super) fn type_(&mut self) -> Parsed {
        grasp_syntax::deep(|| self.type_here())
    }

    fn type_here(&mut self) -> Parsed {
        if self.function_type()? {
            return Ok(());
        }
        self.union()?;
        if self.kind() != T::Extends || self.within.extends || self.begins_line(0) {
            return Ok(());
        }
        // `A extends B ? C : D`
        self.bump();
        let extends = Within {
            extends: true,
            ..Within::default()
        };
        self.inside(extends, Self::type_)?;
        self.expect(T::Question)?;
        self.fresh(Self::type_)?;
        self.expect(T::Colon)?;
        self.fresh(Self::type_)
    }

    /// A type, or what a function finds out: `a is T`, `asserts a`, `asserts a is T`.
    pub(super) fn type_or_test(&mut self) -> Parsed {
        let named = |k| matches!(k, T::Name | T::This);
        let asserts = self.word_then("asserts", named) && self.word(1) != "is";
        if asserts {
            self.bump();
        }
        let tests = named(self.kind()) && self.look(1) == T::Name && self.word(1) == "is";
        if tests && !self.begins_line(1) {
            self.bump();
            self.bump();
            return self.type_();
        }
        if asserts {
            self.bump();
            return Ok(());
        }
        self.type_()
    }

    /// Reads `(a: A) => B` or `new () => A`, if one begins here.
    fn function_type(&mut self) -> Parsed<bool> {
        let begins = match self.kind() {
            T::New | T::Less => true,
            T::Name if self.word(0) == "abstract" => self.look(1) == T::New,
            T::OpenParen => self.begins_parameters(),
            _ => false,
        };
        if !begins {
            return Ok(false);
        }
        self.eat_word("abstract");
        self.eat(T::New);
        self.type_parameters()?;
        self.parameters()?;
        self.expect(T::Arrow)?;
        self.result()?;
        Ok(true)
    }

    /// Whether the bracket here holds parameters, not a type.
    fn begins_parameters(&mut self) -> bool {
        let after = match self.look(1) {
            T::CloseParen | T::Ellipsis => return true,
            T::Name | T::This => 2,
            // `{a, b}: T`: what matters comes after the bracket that closes this one.
            T::OpenBrace | T::OpenBracket => {
                let mut depth = 0;
                let mut i = 1;
                loop {
                    match self.look(i) {
                        T::OpenBrace | T::OpenBracket | T::OpenParen => depth += 1,
                        T::CloseBrace | T::CloseBracket | T::CloseParen => depth -= 1,
                        T::Eof | T::Bad => return false,
                        _ => {}
                    }
                    i += 1;
                    if depth == 0 {
                        break i;
                    }
                }
            }
            _ => return false,
        };
        match self.look(after) {
            T::Colon | T::Comma | T::Question | T::Assign => true,
            T::CloseParen => self.look(after + 1) == T::Arrow,
            _ => false,
        }
    }

    /// `A | B & C`, perhaps with a bar in front.
    fn union(&mut self) -> Parsed {
        loop {
            while matches!(self.kind(), T::Or | T::And) {
                self.bump();
            }
            // A function type can end a union.
            if !self.function_type()? {
                self.part_of_union()?;
            }
            if !matches!(self.kind(), T::Or | T::And) {
                return Ok(());
            }
        }
    }

    /// A type with what stands before it, `keyof A`, and after it, `A[]`.
    fn part_of_union(&mut self) -> Parsed {
        let word = matches!(self.word(0), "keyof" | "unique" | "readonly") && self.type_follows();
        // `?A` is how JSDoc and Flow say that it can be missing.
        if word || self.kind() == T::Question {
            self.bump();
            return grasp_syntax::deep(|| self.part_of_union());
        }
        if self.word(0) == "infer" && self.look(1) == T::Name {
            self.bump();
            self.bump();
            return self.infer_bound();
        }
        self.simple_type()?;
        while self.kind() == T::OpenBracket && !self.begins_line(0) {
            self.bump();
            if self.kind() != T::CloseBracket {
                self.fresh(Self::type_)?;
            }
            self.expect(T::CloseBracket)?;
        }
        Ok(())
    }

    /// Whether a type follows the word here, on the same line or not.
    fn type_follows(&mut self) -> bool {
        let next = self.look(1);
        (next.is_word() && !matches!(next, T::Extends | T::In | T::Instanceof))
            || matches!(
                next,
                T::OpenParen
                    | T::OpenBracket
                    | T::OpenBrace
                    | T::Str
                    | T::Number
                    | T::Template
                    | T::TemplateHead
            )
    }

    /// `extends A` after `infer T`, where it is not the `extends` of a choice.
    fn infer_bound(&mut self) -> Parsed {
        if self.kind() != T::Extends {
            return Ok(());
        }
        let start = self.save();
        self.bump();
        let extends = Within {
            extends: true,
            ..Within::default()
        };
        let read = self.inside(extends, Self::type_).is_ok();
        if !read || (self.kind() == T::Question && !self.within.extends) {
            self.restore(start);
        }
        Ok(())
    }

    fn simple_type(&mut self) -> Parsed {
        match self.kind() {
            T::Name => self.type_name()?,
            T::This | T::Null | T::True | T::False | T::Void | T::Str | T::Number => self.bump(),
            T::Sign => {
                self.bump();
                self.expect(T::Number)?;
            }
            T::Template | T::TemplateHead => self.template_of(Self::type_)?,
            T::Typeof => self.type_of()?,
            T::Import => self.imported_type()?,
            T::OpenParen => {
                self.bump();
                self.fresh(Self::type_)?;
                self.expect(T::CloseParen)?;
            }
            T::OpenBracket => {
                self.bump();
                self.list(T::CloseBracket, Self::tuple_part)?;
            }
            T::OpenBrace => {
                if !self.mapped_type()? {
                    self.type_members(false)?;
                }
            }
            _ => return Err(Stuck),
        }
        Ok(())
    }

    /// `A`, `a.b.C`, `A<B>`, `any`.
    fn type_name(&mut self) -> Parsed {
        let open = self.open();
        let any = self.word(0) == "any";
        self.bump();
        if any && self.kind() != T::Dot {
            self.close(Kind::Any, open);
            return Ok(());
        }
        self.names_after()?;
        self.arguments_after()
    }

    /// `.a.b`, of which nothing is kept.
    fn names_after(&mut self) -> Parsed {
        while self.eat(T::Dot) {
            if !self.kind().is_word() {
                return Err(Stuck);
            }
            self.bump();
        }
        Ok(())
    }

    /// `<A, B>` on the same line, if it is here.
    fn arguments_after(&mut self) -> Parsed {
        if self.starts_with("<") && !self.begins_line(0) {
            self.type_arguments()?;
        }
        Ok(())
    }

    /// `typeof a.b<C>`
    fn type_of(&mut self) -> Parsed {
        self.bump();
        if self.kind() == T::Import {
            return self.imported_type();
        }
        let open = self.open();
        let root = match self.kind() {
            T::Name => Kind::Identifier,
            T::This => Kind::Other,
            _ => return Err(Stuck),
        };
        self.leaf(root);
        self.dotted(open)?;
        self.arguments_after()
    }

    /// `import("a").b<C>`
    fn imported_type(&mut self) -> Parsed {
        let open = self.open();
        self.leaf(Kind::ImportWord);
        self.field(Field::Function);
        self.arguments()?;
        self.close(Kind::Call, open);
        self.names_after()?;
        self.arguments_after()
    }

    /// `A`, `a: A`, `a?: A`, `...A[]`, `A?`
    fn tuple_part(&mut self) -> Parsed {
        self.eat(T::Ellipsis);
        if self.kind().is_word() {
            let optional = usize::from(self.look(1) == T::Question);
            if self.look(1 + optional) == T::Colon {
                self.bump();
                self.eat(T::Question);
                self.bump();
            }
        }
        self.type_()?;
        self.eat(T::Question);
        Ok(())
    }

    /// Reads `{ readonly [A in B as C]?: D }`, if that is what the brace here begins.
    fn mapped_type(&mut self) -> Parsed<bool> {
        let mut i = 1;
        if self.look(i) == T::Sign {
            i += 1;
        }
        if self.look(i) == T::Name && self.word(i) == "readonly" {
            i += 1;
        }
        let mapped = self.look(i) == T::OpenBracket
            && self.look(i + 1) == T::Name
            && self.look(i + 2) == T::In;
        if !mapped {
            return Ok(false);
        }
        for _ in 0..i + 3 {
            self.bump();
        }
        self.fresh(|p| {
            p.type_()?;
            if p.eat_word("as") {
                p.type_()?;
            }
            p.expect(T::CloseBracket)?;
            p.eat(T::Sign);
            p.eat(T::Question);
            if p.eat(T::Colon) {
                p.type_()?;
            }
            if !p.eat(T::Semi) {
                p.eat(T::Comma);
            }
            p.expect(T::CloseBrace)
        })?;
        Ok(true)
    }

    /// `{ a: A; b(): B; [c: string]: C }`. The properties are nodes if they are to be `named`.
    pub(super) fn type_members(&mut self, named: bool) -> Parsed {
        self.expect(T::OpenBrace)?;
        self.fresh(|p| {
            while !p.eat(T::CloseBrace) {
                p.type_member(named)?;
                if !p.eat(T::Comma) {
                    p.end_of_statement()?;
                }
            }
            Ok(())
        })
    }

    fn type_member(&mut self, named: bool) -> Parsed {
        let open = self.open();
        if self.kind() == T::New && matches!(self.look(1), T::OpenParen | T::Less) {
            self.bump();
        }
        if matches!(self.kind(), T::OpenParen | T::Less) {
            return self.signature().map(|_| ());
        }
        self.modifiers(&["readonly", "get", "set"]);
        if self.index_signature()? {
            return Ok(());
        }
        let computed = self.kind() == T::OpenBracket;
        let mark = self.b.mark();
        self.property()?;
        self.field(Field::Name);
        self.eat(T::Question);
        if matches!(self.kind(), T::OpenParen | T::Less) {
            self.signature()?;
            if named {
                self.close(Kind::Signature, open);
            }
            return Ok(());
        }
        if !named && !computed {
            self.b.forget(mark);
        }
        self.annotation()?;
        if named {
            self.close(Kind::Member, open);
        }
        Ok(())
    }

    // -- what stands in angles ------------------------------------------------------

    /// Goes past one `>`, though more may follow it.
    pub(super) fn close_angle(&mut self) -> Parsed {
        if self.kind() != T::Greater && self.starts_with(">") {
            self.reread(tokens::first_angle);
        }
        self.expect(T::Greater)
    }

    /// Goes past one `<`.
    fn open_angle(&mut self) -> Parsed {
        if self.kind() == T::Shift && self.starts_with("<") {
            self.reread(tokens::first_angle);
        }
        self.expect(T::Less)
    }

    /// `<A, B>`
    pub(super) fn type_arguments(&mut self) -> Parsed {
        self.open_angle()?;
        self.fresh(|p| {
            loop {
                p.type_()?;
                if !p.eat(T::Comma) {
                    return p.close_angle();
                }
            }
        })
    }

    /// `<const A extends B = C, in out D>`, if it is here.
    pub(super) fn type_parameters(&mut self) -> Parsed {
        if self.kind() != T::Less {
            return Ok(());
        }
        let open = self.open();
        self.bump();
        self.fresh(|p| {
            while !p.starts_with(">") {
                // Words before the name: `const`, `in`, `out`.
                while p.kind().is_word() && p.look(1).is_word() && p.look(1) != T::Extends {
                    p.bump();
                }
                if p.kind() != T::Name {
                    return Err(Stuck);
                }
                p.bump();
                if p.eat(T::Extends) {
                    p.type_()?;
                }
                if p.eat(T::Assign) {
                    p.type_()?;
                }
                if !p.eat(T::Comma) {
                    break;
                }
            }
            p.close_angle()
        })?;
        self.close(Kind::Other, open);
        Ok(())
    }
}
