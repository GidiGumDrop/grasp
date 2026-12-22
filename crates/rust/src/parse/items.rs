//! Items: functions, types, modules, `use` and the rest.

use super::*;

impl Parser<'_> {
    /// What stands at the top of a file or between the braces of a module, trait or `impl`.
    pub(super) fn item_statement(&mut self) -> Parsed {
        let open = self.open();
        match self.kind() {
            T::Semi => self.leaf(Kind::EmptyStatement),
            T::Pound => self.attribute()?,
            _ if self.item_starts() => self.item()?,
            _ => {
                self.path()?;
                self.macro_call(open)?;
                self.eat(T::Semi);
            }
        }
        Ok(())
    }

    fn items(&mut self) -> Parsed {
        let open = self.open();
        self.expect(T::OpenBrace)?;
        while !self.eat(T::CloseBrace) {
            grasp_syntax::deep(|| self.item_statement())?;
        }
        self.close(Kind::DeclarationList, open);
        self.field(Field::Body);
        Ok(())
    }

    /// Whether an item begins here rather than an expression.
    pub(super) fn item_starts(&self) -> bool {
        let next = self.peek(1);
        match self.kind() {
            T::Fn
            | T::Struct
            | T::Enum
            | T::Trait
            | T::Impl
            | T::Mod
            | T::Type
            | T::Use
            | T::Extern
            | T::Pub => true,
            T::Crate => matches!(
                next,
                T::Fn | T::Struct | T::Enum | T::Const | T::Mod | T::Use
            ),
            T::Static => matches!(next, T::Ident | T::Mut | T::Under) && self.word(1) != "async",
            T::Const => {
                !matches!(next, T::OpenBrace | T::Or | T::Move | T::Static)
                    && !(self.word(1) == "async" && self.starts_closure(2))
            }
            T::Unsafe => next != T::OpenBrace,
            T::Ident => match self.word(0) {
                "union" => next == T::Ident && !matches!(self.peek(2), T::Bang | T::Dot),
                "macro_rules" => next == T::Bang && self.peek(2) == T::Ident,
                "macro" => next == T::Ident && self.peek(2).opens(),
                "auto" => next == T::Trait,
                "async" | "gen" => {
                    matches!(next, T::Fn | T::Unsafe | T::Extern) || self.word(1) == "gen"
                }
                "safe" | "final" => matches!(next, T::Fn | T::Static),
                "default" => {
                    matches!(
                        next,
                        T::Fn | T::Impl | T::Type | T::Const | T::Unsafe | T::Extern
                    ) || self.word(1) == "async"
                }
                _ => false,
            },
            _ => false,
        }
    }

    pub(super) fn item(&mut self) -> Parsed {
        let open = self.open();
        self.visibility()?;
        if self.before_fn() {
            return self.function(open);
        }
        self.item_modifiers()?;
        match self.kind() {
            T::Struct => self.structure(open),
            T::Enum => self.enumeration(open),
            T::Trait => self.trait_(open),
            T::Impl => self.implementation(open),
            T::Mod => self.module(open),
            T::Type => self.type_alias(open),
            T::Use => self.use_item(open),
            T::Extern => self.external(open),
            T::Static | T::Const => self.constant(open),
            T::Ident => match self.word(0) {
                "union" => self.structure(open),
                "macro_rules" | "macro" => self.macro_definition(open),
                _ => Err(Stuck),
            },
            _ => Err(Stuck),
        }
    }

    /// What may stand before `trait`, `impl` and the rest: `unsafe`, `auto`, `default` and, on
    /// nightly, `const` and `impl(crate)`.
    fn item_modifiers(&mut self) -> Parsed {
        loop {
            let next = self.peek(1);
            match self.kind() {
                T::Unsafe => self.bump(),
                T::Const if matches!(next, T::Impl | T::Trait | T::Unsafe) => self.bump(),
                T::Impl
                    if next == T::OpenParen
                        && matches!(self.peek(2), T::Crate | T::SelfValue | T::Super | T::In)
                        && !self.colons(3) =>
                {
                    self.bump();
                    self.skip_brackets()?;
                }
                T::Ident if matches!(self.word(0), "default" | "safe" | "auto") => self.bump(),
                _ => return Ok(()),
            }
        }
    }

    /// `pub`, `pub(crate)`, `pub(in a::b)` or `crate`, if it is here.
    fn visibility(&mut self) -> Parsed {
        let open = self.open();
        if self.eat(T::Pub) {
            let within = matches!(self.peek(1), T::Crate | T::SelfValue | T::Super | T::In);
            // `pub (crate::A)` is a field's type, `pub (crate)` is not.
            if self.kind() == T::OpenParen && within && !self.colons(2) {
                self.skip_brackets()?;
            }
        } else if self.kind() == T::Crate && !self.colons(1) {
            self.bump();
        } else {
            return Ok(());
        }
        self.close(Kind::Visibility, open);
        Ok(())
    }

    /// A struct or union.
    fn structure(&mut self, open: Open) -> Parsed {
        let kind = if self.kind() == T::Struct {
            Kind::Struct
        } else {
            Kind::Union
        };
        self.bump();
        self.name(Kind::TypeIdentifier)?;
        self.type_parameters()?;
        self.where_clause()?;
        let braces = self.kind() == T::OpenBrace;
        self.fields()?;
        if !braces {
            self.where_clause()?;
            self.expect(T::Semi)?;
        }
        self.close(kind, open);
        Ok(())
    }

    /// `{ a: A }` or `(A, B)`, if it is here.
    fn fields(&mut self) -> Parsed {
        let open = self.open();
        if self.eat(T::OpenBrace) {
            self.list(T::CloseBrace, |p| {
                p.skipped_attributes()?;
                let open = p.open();
                p.visibility()?;
                p.eat(T::Unsafe);
                p.name(Kind::FieldIdentifier)?;
                p.expect(T::Colon)?;
                p.type_()?;
                p.field(Field::Type);
                p.default_value()?;
                p.close(Kind::FieldDeclaration, open);
                Ok(())
            })?;
            self.close(Kind::FieldList, open);
        } else if self.eat(T::OpenParen) {
            self.list(T::CloseParen, |p| {
                p.skipped_attributes()?;
                p.visibility()?;
                p.type_()?;
                p.default_value()
            })?;
            self.close(Kind::Other, open);
        } else {
            return Ok(());
        }
        self.field(Field::Body);
        Ok(())
    }

    /// `= x`, if it is here.
    fn default_value(&mut self) -> Parsed {
        if self.eat(T::Eq) {
            self.with_structs(true, Self::expr)?;
            self.field(Field::Value);
        }
        Ok(())
    }

    fn enumeration(&mut self, open: Open) -> Parsed {
        self.bump();
        self.name(Kind::TypeIdentifier)?;
        self.type_parameters()?;
        self.where_clause()?;
        let body = self.open();
        self.expect(T::OpenBrace)?;
        self.list(T::CloseBrace, |p| {
            p.skipped_attributes()?;
            let open = p.open();
            p.visibility()?;
            p.name(Kind::Identifier)?;
            p.fields()?;
            p.default_value()?;
            p.close(Kind::EnumVariant, open);
            Ok(())
        })?;
        self.close(Kind::Other, body);
        self.field(Field::Body);
        self.close(Kind::Enum, open);
        Ok(())
    }

    fn trait_(&mut self, open: Open) -> Parsed {
        self.bump();
        self.name(Kind::TypeIdentifier)?;
        self.type_parameters()?;
        if self.kind() == T::Colon {
            self.bounds()?;
        }
        if self.eat(T::Eq) {
            // A trait alias.
            self.type_()?;
            self.where_clause()?;
            self.expect(T::Semi)?;
        } else {
            self.where_clause()?;
            self.items()?;
        }
        self.close(Kind::Trait, open);
        Ok(())
    }

    /// `impl<T> Trait for Type { .. }`.
    fn implementation(&mut self, open: Open) -> Parsed {
        self.bump();
        // `impl <T as Trait>::Type` has no parameters.
        let generic = !matches!(
            self.peek(1),
            T::Ident | T::And | T::OpenParen | T::OpenBracket
        ) || matches!(self.peek(2), T::Gt | T::Comma | T::Colon | T::Eq)
            && !self.colons(2);
        if self.kind() == T::Lt && generic {
            self.type_parameters()?;
        }
        self.eat(T::Const);
        if self.kind() == T::Bang && self.peek(1) != T::OpenBrace && self.peek(1) != T::For {
            self.bump();
        }
        self.type_()?;
        if self.eat(T::For) {
            self.field(Field::Trait);
            self.type_()?;
        }
        self.field(Field::Type);
        self.where_clause()?;
        self.items()?;
        self.close(Kind::Impl, open);
        Ok(())
    }

    fn module(&mut self, open: Open) -> Parsed {
        self.bump();
        self.name(Kind::Identifier)?;
        if !self.eat(T::Semi) {
            self.items()?;
        }
        self.close(Kind::Module, open);
        Ok(())
    }

    /// `type A<T>: B = C;`; without its value it is a trait's.
    fn type_alias(&mut self, open: Open) -> Parsed {
        self.bump();
        self.name(Kind::TypeIdentifier)?;
        self.type_parameters()?;
        if self.kind() == T::Colon {
            self.bounds()?;
        }
        self.where_clause()?;
        let mut kind = Kind::Other;
        if self.eat(T::Eq) {
            kind = Kind::TypeAlias;
            self.type_()?;
            self.field(Field::Type);
            self.where_clause()?;
        }
        self.expect(T::Semi)?;
        self.close(kind, open);
        Ok(())
    }

    /// `const A: T = x;` or `static mut A: T = x;`.
    fn constant(&mut self, open: Open) -> Parsed {
        let kind = if self.kind() == T::Const {
            Kind::Const
        } else {
            Kind::Static
        };
        self.bump();
        self.eat(T::Mut);
        self.name(Kind::Identifier)?;
        self.type_parameters()?;
        if self.eat(T::Colon) {
            self.type_()?;
            self.field(Field::Type);
        }
        self.default_value()?;
        self.where_clause()?;
        self.expect(T::Semi)?;
        self.close(kind, open);
        Ok(())
    }

    /// `extern crate a as b;` or `extern "C" { .. }`.
    fn external(&mut self, open: Open) -> Parsed {
        self.bump();
        if self.eat(T::Crate) {
            if self.eat(T::SelfValue) {
                // `extern crate self as a;` names this crate.
            } else {
                self.name(Kind::Identifier)?;
            }
            if self.eat(T::As) {
                self.name(Kind::Identifier)?;
                self.field(Field::Alias);
            }
            self.expect(T::Semi)?;
            self.close(Kind::ExternCrate, open);
            return Ok(());
        }
        let _ = self.eat(T::Str) || self.eat(T::RawStr);
        self.items()?;
        self.close(Kind::Other, open);
        Ok(())
    }

    fn macro_definition(&mut self, open: Open) -> Parsed {
        self.bump();
        self.eat(T::Bang);
        self.name(Kind::Identifier)?;
        let braces = self.kind() == T::OpenBrace;
        self.skip_brackets()?;
        if self.kind() == T::OpenBrace && !braces {
            // `macro name(..) { .. }`
            self.skip_brackets()?;
        } else {
            self.eat(T::Semi);
        }
        self.close(Kind::MacroDefinition, open);
        Ok(())
    }

    // -- use ------------------------------------------------------------------------

    fn use_item(&mut self, open: Open) -> Parsed {
        self.bump();
        self.use_tree()?;
        self.field(Field::Arguments);
        self.expect(T::Semi)?;
        self.close(Kind::Use, open);
        Ok(())
    }

    /// `a::b`, `a as b`, `a::*` or `a::{b, c}`.
    fn use_tree(&mut self) -> Parsed {
        let open = self.open();
        if !self.use_ends(0) && !(self.colons(0) && self.use_ends(2)) {
            self.simple_path()?;
            self.field(Field::Path);
            if self.eat(T::As) {
                self.name(Kind::Identifier)?;
                self.field(Field::Alias);
                self.close(Kind::UseAs, open);
                return Ok(());
            }
            if !self.colons(0) {
                return Ok(());
            }
        }
        if self.colons(0) {
            self.at += 2;
        }
        if self.eat(T::Star) {
            self.close(Kind::UseWildcard, open);
            return Ok(());
        }
        let list = self.open();
        self.expect(T::OpenBrace)?;
        self.list(T::CloseBrace, |p| grasp_syntax::deep(|| p.use_tree()))?;
        self.close(Kind::UseList, list);
        if list.start != open.start {
            self.field(Field::List);
            self.close(Kind::ScopedUseList, open);
        }
        Ok(())
    }

    fn use_ends(&self, ahead: usize) -> bool {
        matches!(self.peek(ahead), T::Star | T::OpenBrace)
    }
}
