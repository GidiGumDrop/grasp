//! TypeScript text to tokens, one at a time. What `/`, `<`, `>` and `}` begin depends on what
//! stands before them, so the parser has a token read again where the usual reading is wrong.

use grasp_syntax::scan::{Scanner, Sort, name_start};

type Scan<'s> = Scanner<'s, T>;

/// Kinds of token. Words that are names in some places are `Name`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum T {
    Eof,
    /// What is not a token.
    Bad,
    /// `#name`
    Private,
    Number,
    Str,
    Regex,
    /// `` `text` ``
    Template,
    /// `` `text${ ``
    TemplateHead,
    /// `}text${`
    TemplateMiddle,
    /// `` }text` ``
    TemplateTail,
    /// What lies between the tags of JSX, maybe nothing.
    JsxText,
    OpenParen,
    CloseParen,
    OpenBracket,
    CloseBracket,
    OpenBrace,
    CloseBrace,
    Comma,
    Semi,
    Colon,
    Dot,
    Ellipsis,
    Question,
    QuestionDot,
    At,
    Arrow,
    Assign,
    /// `+=` and the like.
    Update,
    Less,
    /// `>` alone; the parser asks for `>>` and `>=` where they can stand.
    Greater,
    /// `<=`, `>=`
    Relation,
    /// `==`, `!=`, `===`, `!==`
    Equality,
    Shift,
    /// `+`, `-`
    Sign,
    /// `/`, `%`
    Times,
    Star,
    Power,
    And,
    Or,
    Caret,
    AndAnd,
    OrOr,
    Nullish,
    Bang,
    Tilde,
    /// `++`, `--`
    Step,
    // Words, from here on.
    Name,
    Break,
    Case,
    Catch,
    Class,
    Const,
    Continue,
    Debugger,
    Default,
    Delete,
    Do,
    Else,
    Enum,
    Export,
    Extends,
    False,
    Finally,
    For,
    Function,
    If,
    Import,
    In,
    Instanceof,
    New,
    Null,
    Return,
    Super,
    Switch,
    This,
    Throw,
    True,
    Try,
    Typeof,
    Var,
    Void,
    While,
    With,
}

impl T {
    /// Whether it is a word, which can name a property.
    pub fn is_word(self) -> bool {
        self as u8 >= T::Name as u8
    }
}

impl Sort for T {
    const EOF: T = T::Eof;
    const NAME: T = T::Name;

    fn opens(self) -> bool {
        false
    }

    fn more(s: &mut Scan<'_>) {
        if s.at == 0 && s.src.starts_with(b"#!") {
            s.line_end();
            s.comment(0);
        }
        let start = match space(s) {
            Ok(()) => s.at,
            Err(start) => start,
        };
        let kind = match s.rest().first() {
            _ if start < s.at => T::Bad,
            None => T::Eof,
            Some(&b) => token(s, b).unwrap_or(T::Bad),
        };
        s.push(kind, start);
    }
}

/// Goes past spaces, line ends and comments. An error is where a comment without end begins.
fn space(s: &mut Scan<'_>) -> Result<(), usize> {
    loop {
        let start = s.at;
        match s.peek(0) {
            b'\n' => s.newline(),
            b' ' | b'\t' | b'\r' | 0x0b | 0x0c => s.at += 1,
            b'/' if s.peek(1) == b'/' => {
                s.line_end();
                s.comment(start);
            }
            b'/' if s.peek(1) == b'*' => {
                let end = memchr::memmem::find(&s.src[start + 2..], b"*/");
                s.at = end.map_or(s.src.len(), |e| start + e + 4);
                s.note_lines(start);
                s.comment(start);
                if end.is_none() {
                    return Err(start);
                }
            }
            0x80.. => match s.character() {
                Some(c) if c.is_whitespace() || c == '\u{feff}' => s.at += c.len_utf8(),
                _ => return Ok(()),
            },
            _ => return Ok(()),
        }
    }
}

/// Reads the token that begins with `b`; nothing if there is none.
fn token(s: &mut Scan<'_>, b: u8) -> Option<T> {
    let start = s.at;
    match b {
        b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'$' | b'\\' | 0x80.. => {
            if b >= 0x80 && !s.character().is_some_and(name_start) {
                return None;
            }
            name(s);
            Some(keyword(&s.src[start..s.at]))
        }
        b'#' => {
            s.at += 1;
            name(s);
            (s.at > start + 1).then_some(T::Private)
        }
        b'0'..=b'9' => Some(number(s)),
        b'.' if s.peek(1).is_ascii_digit() => Some(number(s)),
        b'"' | b'\'' => {
            s.at += 1;
            let closed = s.quoted(b, start).is_ok();
            s.note_lines(start);
            (closed && !broken(&s.src[start..s.at])).then_some(T::Str)
        }
        b'`' => template(s, T::Template, T::TemplateHead),
        _ => {
            let (kind, len) = punctuation(s.rest())?;
            s.at += len;
            Some(kind)
        }
    }
}

/// Whether a line ends in this quoted text without a backslash before.
fn broken(quoted: &[u8]) -> bool {
    memchr::memchr_iter(b'\n', quoted).any(|i| {
        let line = &quoted[..i];
        !line.strip_suffix(b"\r").unwrap_or(line).ends_with(b"\\")
    })
}

/// Goes past the letters of a name.
fn name(s: &mut Scan<'_>) {
    loop {
        s.name();
        match s.peek(0) {
            b'$' => s.at += 1,
            // `\u0061`, `\u{61}`
            b'\\' if s.peek(1) == b'u' => {
                s.at += 2;
                if s.peek(0) == b'{' {
                    let left = s.src.len() - s.at;
                    s.at += memchr::memchr(b'}', s.rest()).map_or(left, |i| i + 1);
                }
            }
            _ => return,
        }
    }
}

fn number(s: &mut Scan<'_>) -> T {
    if s.peek(0) == b'0' && s.peek(1).is_ascii_alphabetic() {
        // `0x1f`, `0b01`, `0o7`
        s.name();
        return T::Number;
    }
    s.digits();
    if s.peek(0) == b'.' {
        s.at += 1;
        s.digits();
    }
    if matches!(s.peek(0), b'e' | b'E') {
        s.at += 1 + usize::from(matches!(s.peek(1), b'+' | b'-'));
        s.digits();
    }
    if s.peek(0) == b'n' {
        s.at += 1;
    }
    T::Number
}

/// Reads the text of a template from the quote or brace here: up to its end, or to `${`.
fn template(s: &mut Scan<'_>, whole: T, part: T) -> Option<T> {
    let start = s.at;
    s.at += 1;
    let kind = loop {
        let Some(i) = memchr::memchr3(b'`', b'\\', b'$', s.rest()) else {
            s.at = s.src.len();
            break None;
        };
        s.at += i + 1;
        match s.src[s.at - 1] {
            b'`' => break Some(whole),
            b'\\' => s.at = (s.at + 1).min(s.src.len()),
            _ if s.peek(0) == b'{' => {
                s.at += 1;
                break Some(part);
            }
            _ => {}
        }
    };
    s.note_lines(start);
    kind
}

/// What the punctuation at the front of `rest` is, and how long.
fn punctuation(rest: &[u8]) -> Option<(T, usize)> {
    let at = |i: usize| rest.get(i).copied().unwrap_or(0);
    let update = |kind, len: usize| {
        if at(len) == b'=' {
            (T::Update, len + 1)
        } else {
            (kind, len)
        }
    };
    Some(match (at(0), at(1), at(2)) {
        (b'(', ..) => (T::OpenParen, 1),
        (b')', ..) => (T::CloseParen, 1),
        (b'[', ..) => (T::OpenBracket, 1),
        (b']', ..) => (T::CloseBracket, 1),
        (b'{', ..) => (T::OpenBrace, 1),
        (b'}', ..) => (T::CloseBrace, 1),
        (b',', ..) => (T::Comma, 1),
        (b';', ..) => (T::Semi, 1),
        (b':', ..) => (T::Colon, 1),
        (b'@', ..) => (T::At, 1),
        (b'~', ..) => (T::Tilde, 1),
        (b'.', b'.', b'.') => (T::Ellipsis, 3),
        (b'.', ..) => (T::Dot, 1),
        (b'?', b'?', _) => update(T::Nullish, 2),
        // `a ?.5 : b`
        (b'?', b'.', next) if !next.is_ascii_digit() => (T::QuestionDot, 2),
        (b'?', ..) => (T::Question, 1),
        (b'=', b'>', _) => (T::Arrow, 2),
        (b'=' | b'!', b'=', b'=') => (T::Equality, 3),
        (b'=' | b'!', b'=', _) => (T::Equality, 2),
        (b'=', ..) => (T::Assign, 1),
        (b'!', ..) => (T::Bang, 1),
        (b'<', b'<', _) => update(T::Shift, 2),
        (b'<', b'=', _) => (T::Relation, 2),
        (b'<', ..) => (T::Less, 1),
        (b'>', ..) => (T::Greater, 1),
        (b'+', b'+', _) | (b'-', b'-', _) => (T::Step, 2),
        (b'+' | b'-', ..) => update(T::Sign, 1),
        (b'*', b'*', _) => update(T::Power, 2),
        (b'*', ..) => update(T::Star, 1),
        (b'/' | b'%', ..) => update(T::Times, 1),
        (b'&', b'&', _) => update(T::AndAnd, 2),
        (b'&', ..) => update(T::And, 1),
        (b'|', b'|', _) => update(T::OrOr, 2),
        (b'|', ..) => update(T::Or, 1),
        (b'^', ..) => update(T::Caret, 1),
        _ => return None,
    })
}

// -- readings the parser asks for ---------------------------------------------------

/// The regular expression that begins here.
pub fn regex(s: &mut Scan<'_>) {
    let start = s.at;
    s.at += 1;
    let mut class = false;
    let closed = loop {
        match s.peek(0) {
            b'/' if !class => break true,
            b'\n' | 0 => break false,
            b'\\' => s.at += 1,
            b'[' => class = true,
            b']' => class = false,
            _ => {}
        }
        s.at += 1;
    };
    if closed {
        s.at += 1;
        name(s);
    }
    s.at = s.at.min(s.src.len());
    s.push(if closed { T::Regex } else { T::Bad }, start);
}

/// A template after the `}` here.
pub fn template_rest(s: &mut Scan<'_>) {
    let start = s.at;
    let kind = template(s, T::TemplateTail, T::TemplateMiddle);
    s.push(kind.unwrap_or(T::Bad), start);
}

/// `>` with all that belongs to it as an operator.
pub fn greater(s: &mut Scan<'_>) {
    let start = s.at;
    let arrows = s.rest().iter().take(3).take_while(|&&b| b == b'>').count();
    s.at += arrows;
    let kind = match (arrows, s.peek(0)) {
        (1, b'=') => T::Relation,
        (1, _) => T::Greater,
        (_, b'=') => T::Update,
        _ => T::Shift,
    };
    s.at += usize::from(s.peek(0) == b'=');
    s.push(kind, start);
}

/// The first character of a longer operator: the `<` of `<<`, the `>` of `>=`.
pub fn first_angle(s: &mut Scan<'_>) {
    let start = s.at;
    let kind = if s.peek(0) == b'<' {
        T::Less
    } else {
        T::Greater
    };
    s.at += 1;
    s.push(kind, start);
}

/// Text up to a tag or an expression in braces.
pub fn jsx_text(s: &mut Scan<'_>) {
    let start = s.at;
    let left = s.src.len() - s.at;
    s.at += memchr::memchr2(b'<', b'{', s.rest()).unwrap_or(left);
    s.note_lines(start);
    s.push(T::JsxText, start);
}

/// A name, in which `-` can stand.
pub fn jsx_name(s: &mut Scan<'_>) {
    let start = s.at;
    name(s);
    while s.peek(0) == b'-' {
        s.at += 1;
        name(s);
    }
    s.push(if s.at > start { T::Name } else { T::Bad }, start);
}

/// A quoted text, in which nothing hides the quote.
pub fn jsx_string(s: &mut Scan<'_>) {
    let start = s.at;
    let quote = s.peek(0);
    s.at += 1;
    let end = memchr::memchr(quote, s.rest());
    s.at = end.map_or(s.src.len(), |i| s.at + i + 1);
    s.note_lines(start);
    s.push(if end.is_some() { T::Str } else { T::Bad }, start);
}

fn keyword(word: &[u8]) -> T {
    match word {
        b"break" => T::Break,
        b"case" => T::Case,
        b"catch" => T::Catch,
        b"class" => T::Class,
        b"const" => T::Const,
        b"continue" => T::Continue,
        b"debugger" => T::Debugger,
        b"default" => T::Default,
        b"delete" => T::Delete,
        b"do" => T::Do,
        b"else" => T::Else,
        b"enum" => T::Enum,
        b"export" => T::Export,
        b"extends" => T::Extends,
        b"false" => T::False,
        b"finally" => T::Finally,
        b"for" => T::For,
        b"function" => T::Function,
        b"if" => T::If,
        b"import" => T::Import,
        b"in" => T::In,
        b"instanceof" => T::Instanceof,
        b"new" => T::New,
        b"null" => T::Null,
        b"return" => T::Return,
        b"super" => T::Super,
        b"switch" => T::Switch,
        b"this" => T::This,
        b"throw" => T::Throw,
        b"true" => T::True,
        b"try" => T::Try,
        b"typeof" => T::Typeof,
        b"var" => T::Var,
        b"void" => T::Void,
        b"while" => T::While,
        b"with" => T::With,
        _ => T::Name,
    }
}
