//! TypeScript and JavaScript source to a tree. The parser is written by hand for what grasp
//! reads: it takes every valid file, and is lenient about what only a compiler needs to refuse.
//! Of types, the tree holds only what the extractor looks for.

mod classes;
mod exprs;
mod functions;
mod jsx;
mod modules;
mod primary;
mod stmts;
mod tokens;
mod types;

use grasp_syntax::cursor::{Cursor, Open, Parsed, Stuck, list};
use grasp_syntax::tree::{Field, Tree};
use std::collections::HashSet;
use std::ops::{Deref, DerefMut};
use tokens::T;

pub type Node<'t> = grasp_syntax::tree::Node<'t, Kind>;

/// Kinds the extractor tells apart; everything else that holds something is `Other`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    Other,
    Program,
    Identifier,
    /// The name of a member, and the expression in it if it is `[a]`.
    Property,
    // Modules.
    Import,
    ImportSpecifier,
    /// The `a` of `* as a`.
    Namespace,
    Export,
    ExportSpecifier,
    /// `import a = b.c`
    ImportEquals,
    // Declarations.
    Function,
    Method,
    /// A function or method without a body: an overload, or what an interface asks for.
    Signature,
    Parameters,
    Parameter,
    /// `a?`
    OptionalParameter,
    Class,
    /// A class that is a value, or has no name.
    ClassExpression,
    Interface,
    TypeAlias,
    Enum,
    /// The name of one.
    EnumMember,
    /// `namespace a.b { .. }`
    Space,
    /// A field of a class or a property of an interface.
    Member,
    /// One name and its value in `const a = 1, b = 2`.
    Variable,
    /// The type that `:` gives.
    Type,
    /// The type `any`.
    Any,
    // Statements.
    Block,
    ExpressionStatement,
    Return,
    Throw,
    Catch,
    /// `for (a of b)`, `for (a in b)`
    ForEach,
    // Expressions.
    Str,
    Number,
    Template,
    Object,
    /// `a: b` in an object.
    Pair,
    Array,
    FunctionExpression,
    Arrow,
    /// The word in `import(a)`.
    ImportWord,
    Call,
    New,
    Arguments,
    /// `a.b`
    Access,
    /// `a[b]`
    Subscript,
    Parenthesized,
    Await,
    As,
    /// `a = b`
    Assign,
    /// `a += b`
    Update,
    /// `a === b`, `a < b` and the like.
    Compare,
    Binary,
    /// `<a b="c">d</a>`; what it is has the field `Name`, but `<>` has none.
    Element,
    /// `a`, `a="b"`, `a={b}` or `{...b}` in one: a name, a value, or both.
    Attribute,
    /// The `"b"` of `a="b"` there, where a backslash is one.
    Quoted,
    /// `a ? b : c`
    Choice,
}

/// What may stand here depends on what it stands in; brackets start over.
#[derive(Clone, Copy, Default)]
struct Within {
    /// The head of a `for`, where `in` is no operator.
    head: bool,
    /// The type after `extends`, where `?` belongs to what holds it.
    extends: bool,
    /// Between `?` and `:`.
    choice: bool,
    /// A decorator, where `[` begins the name it stands before.
    decorator: bool,
    /// What a class extends, where `<A>` may be the end and says nothing of the value.
    base: bool,
}

struct Parser<'s> {
    cursor: Cursor<'s, T, Kind>,
    /// Whether `<` begins an element rather than `<T>x`.
    jsx: bool,
    within: Within,
    /// The brackets, by offset, found to begin no arrow function.
    plain: HashSet<u32>,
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
pub fn parse(text: &str, jsx: bool) -> Result<Tree<'_, Kind>, u32> {
    let mut p = Parser {
        cursor: Cursor::over(text, Kind::Other),
        jsx,
        within: Within::default(),
        plain: HashSet::new(),
    };
    while p.kind() != T::Eof {
        p.statement().map_err(|Stuck| p.line())?;
    }
    Ok(p.cursor.finish(Kind::Program))
}

impl Parser<'_> {
    /// Reads `one` and commas between, up to the bracket `close`, and goes past it.
    fn list(&mut self, close: T, one: impl FnMut(&mut Self) -> Parsed) -> Parsed {
        self.fresh(|p| list(p, T::Comma, close, one))
    }

    /// Runs `f` within something else.
    fn inside<R>(&mut self, within: Within, f: impl FnOnce(&mut Self) -> R) -> R {
        let before = std::mem::replace(&mut self.within, within);
        let r = f(self);
        self.within = before;
        r
    }

    /// Runs `f` inside brackets.
    fn fresh<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.inside(Within::default(), f)
    }

    /// Whether the word `w` stands here, and `next` follows on the same line.
    fn word_then(&mut self, w: &str, next: impl Fn(T) -> bool) -> bool {
        self.word(0) == w && next(self.look(1)) && !self.begins_line(1)
    }

    /// Whether the token here is the slash of `/` or `/=`, or an angle of `<<` or `>=`.
    fn starts_with(&self, c: &str) -> bool {
        let at = self.tok(0).start as usize;
        self.text.get(at..).is_some_and(|t| t.starts_with(c))
    }

    /// Goes past a semicolon; a closing brace or the end of the line may stand for it.
    fn end_of_statement(&mut self) -> Parsed {
        let closed = matches!(self.kind(), T::CloseBrace | T::Eof);
        if self.eat(T::Semi) || closed || self.begins_line(0) {
            Ok(())
        } else {
            Err(Stuck)
        }
    }

    /// `{ .. }`, a function's or any other.
    fn block(&mut self) -> Parsed {
        grasp_syntax::deep(|| {
            let open = self.open();
            self.expect(T::OpenBrace)?;
            self.fresh(|p| {
                while !p.eat(T::CloseBrace) {
                    p.statement()?;
                }
                Ok(())
            })?;
            self.close(Kind::Block, open);
            Ok(())
        })
    }

    /// `a`, `"a"`, `1`, `#a` or `[a]`: the name of a member.
    fn property(&mut self) -> Parsed {
        let k = self.kind();
        if k.is_word() || matches!(k, T::Str | T::Number | T::Private) {
            self.leaf(Kind::Property);
            return Ok(());
        }
        let open = self.open();
        self.expect(T::OpenBracket)?;
        self.fresh(Self::expr)?;
        self.expect(T::CloseBracket)?;
        self.close(Kind::Property, open);
        Ok(())
    }

    /// Goes past words before the name of a member: `static`, `readonly`, `get`. Such a word
    /// is itself the name when nothing it could stand before follows.
    fn modifiers(&mut self, words: &[&str]) {
        while words.contains(&self.word(0)) {
            let next = self.look(1);
            let names = next.is_word()
                || matches!(
                    next,
                    T::Str | T::Number | T::Private | T::OpenBracket | T::OpenBrace | T::Star
                );
            if !names {
                return;
            }
            self.bump();
        }
    }
}

#[cfg(test)]
mod tests;
