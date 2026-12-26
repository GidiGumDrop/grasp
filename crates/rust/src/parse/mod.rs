//! Rust source to a tree. The parser is written by hand for what grasp reads: it takes every
//! valid file, and is lenient about what only a compiler needs to refuse. What a macro is given
//! is read as a list of expressions where it is one.

mod exprs;
mod functions;
mod items;
mod kinds;
mod lexer;
mod paths;
mod patterns;
mod stmts;
mod tokens;
mod types;

use grasp_syntax::cursor::{Cursor, Open, Parsed, Stuck, list};
use grasp_syntax::scan::Sort;
use grasp_syntax::tree::{Field, Tree, line_at};
pub use kinds::Kind;
use lexer::lex;
use std::ops::{Deref, DerefMut};
use tokens::T;

pub type Node<'t> = grasp_syntax::tree::Node<'t, Kind>;

struct Parser<'s> {
    cursor: Cursor<'s, T, Kind>,
    /// Whether `name {` may begin a struct expression here: not in the head of an `if`.
    structs: bool,
}

impl<'s> Deref for Parser<'s> {
    type Target = Cursor<'s, T, Kind>;

    fn deref(&self) -> &Self::Target {
        &self.cursor
    }
}

impl DerefMut for Parser<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.cursor
    }
}

/// The tree of `text`, or the line of its first syntax error.
pub fn parse(text: &str) -> Result<Tree<'_, Kind>, u32> {
    let tokens = lex(text).map_err(|at| line_at(text, at))?;
    let mut p = Parser {
        cursor: Cursor::new(text, tokens, Kind::Other),
        structs: true,
    };
    while p.kind() != T::Eof {
        p.item_statement().map_err(|Stuck| p.line())?;
    }
    Ok(p.cursor.finish(Kind::SourceFile))
}

/// The names among what the macro call `n` is given, those inside further brackets left out.
pub fn macro_names(n: Node<'_>) -> Vec<&str> {
    let name = n.first().map_or(0, |name| name.end() - n.start());
    let text = &n.text()[name as usize..];
    let Ok(tokens) = lex(text) else {
        return vec![];
    };
    let mut names = vec![];
    // Past the `!` and the bracket.
    let mut i = 2;
    while let Some(t) = tokens.all.get(i) {
        match t.kind {
            T::Ident => names.push(&text[t.start as usize..t.end as usize]),
            k if k.opens() => i = t.end as usize,
            _ => {}
        }
        i += 1;
    }
    names
}

/// The names that `"{a} {b:?}"` holds when a macro is given it.
pub fn inline_names(text: &str) -> Vec<&str> {
    let mut names = vec![];
    let mut rest = text;
    while let Some((_, after)) = rest.split_once('{') {
        if let Some(escaped) = after.strip_prefix('{') {
            rest = escaped;
            continue;
        }
        let end = after.find([':', '}']).unwrap_or(0);
        let name = after[..end].trim_end();
        let starts = name.starts_with(|c: char| c.is_alphabetic() || c == '_');
        if starts && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            names.push(name);
        }
        rest = after;
    }
    names
}

impl Parser<'_> {
    fn colons(&self, ahead: usize) -> bool {
        self.pair(ahead, T::Colon, T::Colon)
    }

    fn arrow(&self) -> bool {
        self.pair(0, T::Minus, T::Gt)
    }

    /// `..`, `...` or `..=`: how many tokens it is.
    fn dots(&self) -> Option<usize> {
        if !self.pair(0, T::Dot, T::Dot) {
            return None;
        }
        let more = self.pair(1, T::Dot, T::Dot) || self.pair(1, T::Dot, T::Eq);
        Some(2 + usize::from(more))
    }

    /// `=`, not the start of `==` or `=>`.
    fn equals(&self) -> bool {
        self.kind() == T::Eq && !self.pair(0, T::Eq, T::Eq) && !self.pair(0, T::Eq, T::Gt)
    }

    fn name(&mut self, kind: Kind) -> Parsed {
        if !matches!(self.kind(), T::Ident | T::Under) {
            return Err(Stuck);
        }
        self.leaf(kind);
        self.field(Field::Name);
        Ok(())
    }

    /// Reads `one` and commas between, up to the bracket `close`, and goes past it.
    fn list(&mut self, close: T, one: impl FnMut(&mut Self) -> Parsed) -> Parsed {
        list(self, T::Comma, close, one)
    }

    /// Runs `f` where struct expressions are allowed, or not.
    fn with_structs<R>(&mut self, allowed: bool, f: impl FnOnce(&mut Self) -> R) -> R {
        let before = std::mem::replace(&mut self.structs, allowed);
        let r = f(self);
        self.structs = before;
        r
    }

    // -- attributes -----------------------------------------------------------------

    fn attributes(&mut self) -> Parsed {
        while self.kind() == T::Pound {
            self.attribute()?;
        }
        Ok(())
    }

    /// `#[path]`, `#[path = value]`, `#[path(..)]`, and the same after `#!`.
    fn attribute(&mut self) -> Parsed {
        let open = self.open();
        self.bump();
        let inner = self.eat(T::Bang);
        if self.kind() != T::OpenBracket {
            return Err(Stuck);
        }
        self.bump();
        let inside = self.open();
        // `#[unsafe(no_mangle)]` is the attribute inside.
        let wrapped = self.kind() == T::Unsafe && self.peek(1) == T::OpenParen;
        if wrapped {
            self.at += 2;
        }
        self.simple_path()?;
        if self.equals() {
            self.bump();
            self.with_structs(true, Self::expr)?;
            self.field(Field::Value);
        } else if self.kind().opens() {
            self.skip_brackets()?;
        }
        if wrapped {
            self.expect(T::CloseParen)?;
        }
        self.close(Kind::Attribute, inside);
        self.expect(T::CloseBracket)?;
        let kind = if inner {
            Kind::InnerAttributeItem
        } else {
            Kind::AttributeItem
        };
        self.close(kind, open);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
