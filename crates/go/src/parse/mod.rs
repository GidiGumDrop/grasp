//! Go source to a tree. The parser is written by hand for what grasp reads: it takes every
//! valid file, and is lenient about what only a compiler needs to refuse.

mod decls;
mod exprs;
mod stmts;
mod tokens;
mod types;

use grasp_syntax::cursor::{Cursor, Open, Parsed, Stuck, list};
use grasp_syntax::tree::{Field, Tree, line_at};
use std::ops::{Deref, DerefMut};
use tokens::{T, lex};

pub type Node<'t> = grasp_syntax::tree::Node<'t, Kind>;

/// Kinds the extractor tells apart; everything else that holds something is `Other`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    Other,
    SourceFile,
    Identifier,
    TypeIdentifier,
    FieldIdentifier,
    // Declarations.
    Import,
    /// `type A B` and `type A = B`.
    TypeSpec,
    ConstSpec,
    VarSpec,
    Function,
    Method,
    Parameter,
    // Types.
    Struct,
    FieldDeclaration,
    Interface,
    /// What an interface asks for: a name, parameters and a result.
    Signature,
    Pointer,
    GenericType,
    QualifiedType,
    // Statements.
    Block,
    ExpressionStatement,
    ExpressionList,
    /// `a = b`, `a := b` and `a += b`.
    Assign,
    /// `a, b := range c`
    Range,
    If,
    Return,
    // Expressions.
    Str,
    Int,
    Binary,
    NotEqual,
    /// `==`, `<` and the like.
    Compare,
    /// `T{a, b: c}`: the type, and a node of what is in it.
    Composite,
    KeyValue,
    Call,
    Arguments,
    Selector,
    /// `a[i]`, and `f[T]` when nothing calls it.
    Index,
    Parenthesized,
    TypeAssertion,
    /// The `x.(type)` of a switch.
    TypeSwitch,
    FuncLiteral,
}

struct Parser<'s> {
    cursor: Cursor<'s, T, Kind>,
    /// Whether `name {` may begin a composite literal here: not in the head of an `if`.
    composites: bool,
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
        composites: true,
    };
    while p.kind() != T::Eof {
        p.top_level().map_err(|Stuck| p.line())?;
    }
    Ok(p.cursor.finish(Kind::SourceFile))
}

impl Parser<'_> {
    /// Reads `one` and commas between, up to the bracket `close`, and goes past it.
    fn list(&mut self, close: T, one: impl FnMut(&mut Self) -> Parsed) -> Parsed {
        list(self, T::Comma, close, one)
    }

    /// Runs `f` where composite literals are allowed, or not.
    fn with_composites<R>(&mut self, allowed: bool, f: impl FnOnce(&mut Self) -> R) -> R {
        let before = std::mem::replace(&mut self.composites, allowed);
        let r = f(self);
        self.composites = before;
        r
    }

    fn name(&mut self, kind: Kind) -> Parsed {
        if self.kind() != T::Ident {
            return Err(Stuck);
        }
        self.leaf(kind);
        self.field(Field::Name);
        Ok(())
    }

    /// `a, b, c`, each a name of the node to come.
    fn names(&mut self, kind: Kind) -> Parsed {
        self.name(kind)?;
        while self.eat(T::Comma) {
            self.name(kind)?;
        }
        Ok(())
    }

    /// The end of a statement or declaration; a closing bracket may stand for it.
    fn end_of_line(&mut self) -> Parsed {
        let closed = matches!(self.kind(), T::CloseParen | T::CloseBrace | T::Eof);
        if self.eat(T::Semi) || closed {
            Ok(())
        } else {
            Err(Stuck)
        }
    }
}

#[cfg(test)]
mod tests;
