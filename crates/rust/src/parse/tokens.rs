//! What a token is.

use grasp_syntax::scan::Sort;

/// A token's kind.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum T {
    Eof,
    Ident,
    /// `_`
    Under,
    Lifetime,
    Int,
    Float,
    Str,
    RawStr,
    Char,
    // Keywords that are never names.
    As,
    Break,
    Const,
    Continue,
    Crate,
    Else,
    Enum,
    Extern,
    False,
    Fn,
    For,
    If,
    Impl,
    In,
    Let,
    Loop,
    Match,
    Mod,
    Move,
    Mut,
    Pub,
    Ref,
    Return,
    SelfValue,
    Static,
    Struct,
    Super,
    Trait,
    True,
    Type,
    Unsafe,
    Use,
    Where,
    While,
    // Brackets.
    OpenParen,
    OpenBracket,
    OpenBrace,
    CloseParen,
    CloseBracket,
    CloseBrace,
    // Punctuation.
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    Bang,
    And,
    Or,
    Eq,
    Lt,
    Gt,
    At,
    Dot,
    Comma,
    Semi,
    Colon,
    Pound,
    Dollar,
    Question,
    Tilde,
}

impl Sort for T {
    const EOF: T = T::Eof;
    const NAME: T = T::Ident;

    fn opens(self) -> bool {
        matches!(self, T::OpenParen | T::OpenBracket | T::OpenBrace)
    }
}

/// The kind of a word: a keyword, or a name.
pub fn keyword(word: &[u8]) -> T {
    match word {
        b"_" => T::Under,
        b"as" => T::As,
        b"break" => T::Break,
        b"const" => T::Const,
        b"continue" => T::Continue,
        b"crate" => T::Crate,
        b"else" => T::Else,
        b"enum" => T::Enum,
        b"extern" => T::Extern,
        b"false" => T::False,
        b"fn" => T::Fn,
        b"for" => T::For,
        b"if" => T::If,
        b"impl" => T::Impl,
        b"in" => T::In,
        b"let" => T::Let,
        b"loop" => T::Loop,
        b"match" => T::Match,
        b"mod" => T::Mod,
        b"move" => T::Move,
        b"mut" => T::Mut,
        b"pub" => T::Pub,
        b"ref" => T::Ref,
        b"return" => T::Return,
        b"self" => T::SelfValue,
        b"static" => T::Static,
        b"struct" => T::Struct,
        b"super" => T::Super,
        b"trait" => T::Trait,
        b"true" => T::True,
        b"type" => T::Type,
        b"unsafe" => T::Unsafe,
        b"use" => T::Use,
        b"where" => T::Where,
        b"while" => T::While,
        _ => T::Ident,
    }
}
