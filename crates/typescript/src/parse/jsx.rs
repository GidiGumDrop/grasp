//! JSX: elements hold the values of their attributes and the expressions between their tags.

use super::*;

impl Parser<'_> {
    /// `<a b="c" {...d}>{e}</a>`, `<a />` or `<>f</>`. After one that stands `nested` in
    /// another comes the other's text.
    pub(super) fn element(&mut self, nested: bool) -> Parsed {
        grasp_syntax::deep(|| self.element_here(nested))
    }

    fn element_here(&mut self, nested: bool) -> Parsed {
        let open = self.open();
        self.expect(T::Less)?;
        if self.kind() != T::Greater {
            self.element_name()?;
            self.field(Field::Name);
            if self.kind() == T::Less {
                self.type_arguments()?;
            }
            while !matches!(self.kind(), T::Greater | T::Times) {
                self.attribute()?;
            }
        }
        if !self.eat(T::Times) {
            self.contents()?;
        }
        if self.kind() != T::Greater {
            return Err(Stuck);
        }
        if nested {
            self.bump_into(tokens::jsx_text);
        } else {
            self.bump();
        }
        self.close(Kind::Element, open);
        Ok(())
    }

    /// From the `>` that ends the first tag to the one that ends the last.
    fn contents(&mut self) -> Parsed {
        if self.kind() != T::Greater {
            return Err(Stuck);
        }
        self.bump_into(tokens::jsx_text);
        loop {
            self.expect(T::JsxText)?;
            match self.kind() {
                T::OpenBrace => {
                    self.bump();
                    self.braces()?;
                    self.bump_into(tokens::jsx_text);
                }
                _ if self.look(1) != T::Times => self.element(true)?,
                _ => {
                    self.bump();
                    self.bump();
                    if self.kind() != T::Greater {
                        let mark = self.b.mark();
                        self.element_name()?;
                        self.b.forget(mark);
                    }
                    return Ok(());
                }
            }
        }
    }

    /// `a}`, `...a}` or `}`, up to the brace.
    fn braces(&mut self) -> Parsed {
        if self.kind() != T::CloseBrace {
            self.eat(T::Ellipsis);
            self.fresh(Self::expr)?;
        }
        if self.kind() == T::CloseBrace {
            Ok(())
        } else {
            Err(Stuck)
        }
    }

    /// `a`, `a-b`, `a:b`, `A.b.C`
    fn element_name(&mut self) -> Parsed {
        let open = self.open();
        self.jsx_name(Kind::Identifier)?;
        while self.eat(T::Dot) {
            self.field(Field::Value);
            self.jsx_name(Kind::Property)?;
            self.field(Field::Field);
            self.close(Kind::Access, open);
        }
        if self.eat(T::Colon) {
            self.jsx_name(Kind::Property)?;
            self.close(Kind::Other, open);
        }
        Ok(())
    }

    fn jsx_name(&mut self, kind: Kind) -> Parsed {
        if !self.kind().is_word() {
            return Err(Stuck);
        }
        self.reread(tokens::jsx_name);
        self.leaf(kind);
        Ok(())
    }

    /// `a`, `a="b"`, `a={b}`, `a=<b />` or `{...a}`.
    fn attribute(&mut self) -> Parsed {
        let open = self.open();
        if self.kind() == T::OpenBrace {
            self.attribute_value()?;
        } else {
            self.jsx_name(Kind::Property)?;
            if self.eat(T::Colon) {
                self.jsx_name(Kind::Property)?;
                self.close(Kind::Property, open);
            }
            self.field(Field::Name);
            if self.eat(T::Assign) {
                self.attribute_value()?;
            }
        }
        self.close(Kind::Attribute, open);
        Ok(())
    }

    fn attribute_value(&mut self) -> Parsed {
        let mark = self.b.mark();
        if self.starts_with("\"") || self.starts_with("'") {
            self.reread(tokens::jsx_string);
            if self.kind() != T::Str {
                return Err(Stuck);
            }
            self.leaf(Kind::Quoted);
        } else if self.eat(T::OpenBrace) {
            self.braces()?;
            self.bump();
        } else {
            self.element(false)?;
        }
        // Between braces there may be only a comment.
        if self.b.mark() > mark {
            self.field(Field::Value);
        }
        Ok(())
    }
}
