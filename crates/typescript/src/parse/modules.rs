//! Imports and exports.

use super::*;

impl Parser<'_> {
    /// `import a, {b as c} from "d"`, `import * as a from "b"`, `import "a"`, `import a = b.c`.
    pub(super) fn import(&mut self, open: Open) -> Parsed {
        self.bump();
        if self.kind() == T::Str {
            return self.from(open, Kind::Import);
        }
        // `type` here is a word before the names, unless it is itself the name.
        let next = self.look(1);
        let names = matches!(next, T::Name | T::OpenBrace | T::Star);
        let word = matches!(self.word(0), "type" | "defer" | "source");
        if word && names && (self.word(1) != "from" || self.look(2) != T::Str) {
            self.bump();
        }
        if self.kind() == T::Name {
            self.leaf(Kind::Identifier);
            if self.eat(T::Assign) {
                // `import a = require("b")`, `import a = b.c`
                self.field(Field::Name);
                self.assign()?;
                self.field(Field::Value);
                self.end_of_statement()?;
                self.close(Kind::ImportEquals, open);
                return Ok(());
            }
            self.eat(T::Comma);
        }
        if self.eat(T::Star) {
            self.namespace_name()?;
        } else if self.eat(T::OpenBrace) {
            self.specifiers(Kind::ImportSpecifier)?;
        }
        if !self.eat_word("from") {
            return Err(Stuck);
        }
        self.from(open, Kind::Import)
    }

    /// `"a" with {type: "json"};`, the end of an import or export of `kind`.
    fn from(&mut self, open: Open, kind: Kind) -> Parsed {
        if self.kind() != T::Str {
            return Err(Stuck);
        }
        self.leaf(Kind::Str);
        self.field(Field::Path);
        let old = self.word(0) == "assert" && !self.begins_line(0);
        if old || self.kind() == T::With {
            self.bump();
            let mark = self.b.mark();
            self.expect(T::OpenBrace)?;
            self.list(T::CloseBrace, |p| {
                p.property()?;
                p.expect(T::Colon)?;
                p.assign()
            })?;
            self.b.forget(mark);
        }
        self.end_of_statement()?;
        self.close(kind, open);
        Ok(())
    }

    /// `as a`, after a star.
    fn namespace_name(&mut self) -> Parsed {
        if !self.eat_word("as") {
            return Err(Stuck);
        }
        self.name_or_text(Kind::Namespace)
    }

    fn name_or_text(&mut self, kind: Kind) -> Parsed {
        if !self.kind().is_word() && self.kind() != T::Str {
            return Err(Stuck);
        }
        self.leaf(kind);
        Ok(())
    }

    /// `a, b as c, type d }`, each a node of `kind`.
    fn specifiers(&mut self, kind: Kind) -> Parsed {
        self.list(T::CloseBrace, |p| {
            let open = p.open();
            if p.word(0) == "type" {
                // `type a`, `type as b`; but `type`, and `type as a` for one named `type`.
                let next = p.look(1);
                let renames = p.word(1) == "as" && p.look(2).is_word() && p.word(2) != "as";
                if (next.is_word() || next == T::Str) && !renames {
                    p.bump();
                }
            }
            p.name_or_text(Kind::Identifier)?;
            p.field(Field::Name);
            if p.eat_word("as") {
                p.name_or_text(Kind::Identifier)?;
                p.field(Field::Alias);
            }
            p.close(kind, open);
            Ok(())
        })
    }

    /// An export begun at `open`, perhaps with decorators.
    pub(super) fn export(&mut self, open: Open) -> Parsed {
        self.bump();
        if self.word(0) == "type" && matches!(self.look(1), T::OpenBrace | T::Star) {
            self.bump();
        }
        match self.kind() {
            T::Star => {
                self.bump();
                if self.word(0) == "as" {
                    self.namespace_name()?;
                }
                if !self.eat_word("from") {
                    return Err(Stuck);
                }
                return self.from(open, Kind::Export);
            }
            T::OpenBrace => {
                self.bump();
                self.specifiers(Kind::ExportSpecifier)?;
                if self.eat_word("from") {
                    return self.from(open, Kind::Export);
                }
                self.end_of_statement()?;
            }
            T::Default => {
                self.bump();
                self.default()?;
            }
            T::Assign => {
                self.bump();
                self.expr()?;
                self.end_of_statement()?;
            }
            T::Name if self.word(0) == "as" => {
                // `export as namespace a`
                self.bump();
                self.bump();
                self.bump();
                self.end_of_statement()?;
            }
            _ => self.statement()?,
        }
        self.close(Kind::Export, open);
        Ok(())
    }

    /// What `export default` stands before: a declaration, or a value.
    fn default(&mut self) -> Parsed {
        let open = self.open();
        match self.kind() {
            T::Function => return self.function(open, true),
            T::Class => return self.class(open, true),
            T::At => {
                self.decorators()?;
                return self.class(open, true);
            }
            T::Name => {
                if self.word_then("async", |k| k == T::Function) {
                    self.bump();
                    return self.function(open, true);
                }
                if self.word_then("abstract", |k| k == T::Class) {
                    return self.class(open, true);
                }
                if self.word_then("interface", |k| k == T::Name) {
                    return self.interface();
                }
            }
            _ => {}
        }
        self.assign()?;
        self.end_of_statement()
    }
}
