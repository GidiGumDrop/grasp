//! Go source to tokens, with the semicolons that line ends stand for.

use grasp_syntax::scan::{Scanner, Sort, Tokens, name_start};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum T {
    Eof,
    Ident,
    Int,
    /// Every other number, and characters.
    Literal,
    Str,
    // Keywords.
    Break,
    Case,
    Chan,
    Const,
    Continue,
    Default,
    Defer,
    Else,
    Fallthrough,
    For,
    Func,
    Go,
    Goto,
    If,
    Import,
    Interface,
    Map,
    Package,
    Range,
    Return,
    Select,
    Struct,
    Switch,
    Type,
    Var,
    // Punctuation.
    OpenParen,
    OpenBracket,
    OpenBrace,
    CloseParen,
    CloseBracket,
    CloseBrace,
    Comma,
    /// `;`, or the end of a line that ends a statement.
    Semi,
    Colon,
    Dot,
    Ellipsis,
    /// `:=`
    Define,
    /// `=`
    Assign,
    /// `+=` and the like.
    Update,
    /// `++` or `--`.
    Step,
    /// `<-`
    Arrow,
    Star,
    And,
    Or,
    Tilde,
    Bang,
    /// `+`, `-`, `^`: before a value, or between two.
    Sign,
    /// `/`, `%`, `<<`, `>>` or `&^`.
    Times,
    NotEqual,
    /// The other comparisons.
    Compare,
    AndAnd,
    OrOr,
}

impl Sort for T {
    const EOF: T = T::Eof;
    const NAME: T = T::Ident;

    /// Brackets are not paired: nothing here is skipped.
    fn opens(self) -> bool {
        false
    }
}

/// Whether a line that ends with this token ends a statement.
fn ends(k: T) -> bool {
    matches!(
        k,
        T::Ident
            | T::Int
            | T::Literal
            | T::Str
            | T::Break
            | T::Continue
            | T::Fallthrough
            | T::Return
            | T::Step
            | T::CloseParen
            | T::CloseBracket
            | T::CloseBrace
    )
}

/// The tokens of `text`, or the offset of what is not one.
pub fn lex(text: &str) -> Result<Tokens<T>, u32> {
    let mut s = Scanner::new(text);
    while token(&mut s)? {}
    line_ends(&mut s);
    Ok(s.finish())
}

/// The semicolon that the end of a line is after some tokens.
fn line_ends(s: &mut Scanner<'_, T>) {
    if s.out.all.last().is_some_and(|t| ends(t.kind)) {
        s.push(T::Semi, s.at);
    }
}

/// Reads one token, or the space or comment before one; false at the end.
fn token(s: &mut Scanner<'_, T>) -> Result<bool, u32> {
    let start = s.at;
    let Some(&b) = s.rest().first() else {
        return Ok(false);
    };
    match b {
        b'\n' => {
            line_ends(s);
            s.newline();
        }
        b' ' | b'\t' | b'\r' => s.at += 1,
        b'/' if s.peek(1) == b'/' => {
            s.line_end();
            s.comment(start);
        }
        b'/' if s.peek(1) == b'*' => {
            let end = memchr::memmem::find(&s.src[start + 2..], b"*/").ok_or(start as u32)?;
            let end = start + end + 4;
            if memchr::memchr(b'\n', &s.src[start..end]).is_some() {
                line_ends(s);
            }
            s.at = end;
            s.note_lines(start);
            s.comment(start);
        }
        b'"' | b'\'' => {
            s.at += 1;
            s.quoted(b, start)?;
            s.push(if b == b'"' { T::Str } else { T::Literal }, start);
        }
        b'`' => {
            let end = memchr::memchr(b'`', &s.src[start + 1..]).ok_or(start as u32)?;
            s.at += end + 2;
            s.note_lines(start);
            s.push(T::Str, start);
        }
        b'0'..=b'9' => number(s, start),
        b'.' if s.peek(1).is_ascii_digit() => number(s, start),
        b'a'..=b'z' | b'A'..=b'Z' | b'_' | 0x80.. => {
            if s.character().is_some_and(|c| !name_start(c)) {
                return Err(start as u32);
            }
            s.name();
            s.push(keyword(&s.src[start..s.at]), start);
        }
        _ => {
            let (kind, len) = punctuation(s.rest()).ok_or(start as u32)?;
            s.at += len;
            s.push(kind, start);
        }
    }
    Ok(true)
}

fn number(s: &mut Scanner<'_, T>, start: usize) {
    let mut kind = T::Int;
    let hex = s.peek(0) == b'0' && matches!(s.peek(1), b'x' | b'X');
    // The digits of any base and the letters among them, a point, and an exponent's sign.
    loop {
        s.name();
        let exponent = match s.src[s.at - usize::from(s.at > start)] {
            b'e' | b'E' => !hex,
            b'p' | b'P' => hex,
            _ => false,
        };
        let signed = exponent && matches!(s.peek(0), b'+' | b'-');
        if exponent || s.peek(0) == b'.' {
            kind = T::Literal;
        }
        if !signed && s.peek(0) != b'.' {
            break;
        }
        s.at += 1;
    }
    if s.src[s.at - 1] == b'i' {
        kind = T::Literal;
    }
    s.push(kind, start);
}

/// What the punctuation at the front of `rest` is, and how long.
fn punctuation(rest: &[u8]) -> Option<(T, usize)> {
    let at = |i: usize| rest.get(i).copied().unwrap_or(0);
    let update = |kind| {
        if at(1) == b'=' {
            (T::Update, 2)
        } else {
            (kind, 1)
        }
    };
    Some(match (at(0), at(1), at(2)) {
        (b'(', ..) => (T::OpenParen, 1),
        (b'[', ..) => (T::OpenBracket, 1),
        (b'{', ..) => (T::OpenBrace, 1),
        (b')', ..) => (T::CloseParen, 1),
        (b']', ..) => (T::CloseBracket, 1),
        (b'}', ..) => (T::CloseBrace, 1),
        (b',', ..) => (T::Comma, 1),
        (b';', ..) => (T::Semi, 1),
        (b'~', ..) => (T::Tilde, 1),
        (b'.', b'.', b'.') => (T::Ellipsis, 3),
        (b'.', ..) => (T::Dot, 1),
        (b':', b'=', _) => (T::Define, 2),
        (b':', ..) => (T::Colon, 1),
        (b'=', b'=', _) => (T::Compare, 2),
        (b'=', ..) => (T::Assign, 1),
        (b'!', b'=', _) => (T::NotEqual, 2),
        (b'!', ..) => (T::Bang, 1),
        (b'<', b'<', b'=') | (b'>', b'>', b'=') | (b'&', b'^', b'=') => (T::Update, 3),
        (b'<', b'<', _) | (b'>', b'>', _) | (b'&', b'^', _) => (T::Times, 2),
        (b'<', b'-', _) => (T::Arrow, 2),
        (b'<' | b'>', b'=', _) => (T::Compare, 2),
        (b'<' | b'>', ..) => (T::Compare, 1),
        (b'&', b'&', _) => (T::AndAnd, 2),
        (b'|', b'|', _) => (T::OrOr, 2),
        (b'+', b'+', _) | (b'-', b'-', _) => (T::Step, 2),
        (b'&', ..) => update(T::And),
        (b'|', ..) => update(T::Or),
        (b'+' | b'-' | b'^', ..) => update(T::Sign),
        (b'*', ..) => update(T::Star),
        (b'/' | b'%', ..) => update(T::Times),
        _ => return None,
    })
}

fn keyword(word: &[u8]) -> T {
    match word {
        b"break" => T::Break,
        b"case" => T::Case,
        b"chan" => T::Chan,
        b"const" => T::Const,
        b"continue" => T::Continue,
        b"default" => T::Default,
        b"defer" => T::Defer,
        b"else" => T::Else,
        b"fallthrough" => T::Fallthrough,
        b"for" => T::For,
        b"func" => T::Func,
        b"go" => T::Go,
        b"goto" => T::Goto,
        b"if" => T::If,
        b"import" => T::Import,
        b"interface" => T::Interface,
        b"map" => T::Map,
        b"package" => T::Package,
        b"range" => T::Range,
        b"return" => T::Return,
        b"select" => T::Select,
        b"struct" => T::Struct,
        b"switch" => T::Switch,
        b"type" => T::Type,
        b"var" => T::Var,
        _ => T::Ident,
    }
}

#[cfg(test)]
mod tests {
    use super::{T, lex};

    fn kinds(s: &str) -> Vec<T> {
        let all = lex(s).map(|t| t.all).unwrap_or_default();
        all.iter().map(|t| t.kind).collect()
    }

    #[test]
    fn line_ends_are_semicolons_after_a_statement() {
        let want = [
            T::Ident,
            T::Semi,
            T::Ident,
            T::Dot,
            T::Ident,
            T::Semi,
            T::Step,
            T::Semi,
            T::CloseBrace,
            T::Semi,
            T::Eof,
        ];
        assert_eq!(kinds("a // x\nb.\nc /* \n */ ++\n}"), want);
    }

    #[test]
    fn numbers_and_quotes() {
        use T::*;
        assert_eq!(
            kinds("1 0xE+1 1e+5 .5 1.5 0x1p-2 3i 'a' '\\'' `a\nb` \"\\\"\""),
            [
                Int, Int, Sign, Int, Literal, Literal, Literal, Literal, Literal, Literal, Literal,
                Str, Str, Semi, Eof
            ]
        );
        assert_eq!(
            kinds("a[1:]"),
            [Ident, OpenBracket, Int, Colon, CloseBracket, Semi, Eof]
        );
    }

    #[test]
    fn what_does_not_close_is_an_error() {
        assert_eq!(lex("a `b").err(), Some(2));
        assert_eq!(lex("a /* b").err(), Some(2));
        assert_eq!(lex("a # b").err(), Some(2));
    }
}
