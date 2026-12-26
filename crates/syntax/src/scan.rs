//! What reading any language from text to tokens shares.

/// A language's own kinds of token.
pub trait Sort: Copy + PartialEq {
    const EOF: Self;
    const NAME: Self;

    /// Whether it is an opening bracket, whose token's `end` is the index of the closing one.
    fn opens(self) -> bool;

    /// Reads one more token, in a language that reads them as the parser asks. The others have
    /// read all of them before it starts.
    fn more(_: &mut Scanner<'_, Self>) {}
}

#[derive(Clone, Copy, Debug)]
pub struct Token<S> {
    pub kind: S,
    pub start: u32,
    pub end: u32,
}

/// The tokens of one file, and what lies between them.
pub struct Tokens<S> {
    /// Ends with an `EOF`.
    pub all: Vec<Token<S>>,
    /// Where each line begins.
    pub lines: Vec<u32>,
    pub comments: Vec<(u32, u32)>,
}

/// Goes through a text from the front, gathering tokens. An error is the offset of what is
/// not one.
pub struct Scanner<'s, S> {
    pub text: &'s str,
    pub src: &'s [u8],
    pub at: usize,
    pub out: Tokens<S>,
}

/// Whether a name may begin with `c`.
pub fn name_start(c: char) -> bool {
    c == '_' || c.is_alphabetic() || unicode_ident::is_xid_start(c)
}

/// Whether a name may begin with a character whose first byte is `b`.
pub fn name_start_byte(b: u8) -> bool {
    b >= 0x80 || b == b'_' || b.is_ascii_alphabetic()
}

/// Whether a name may go on with `c`: a letter, a digit, a mark on a letter such as the vowels of
/// Thai and Hindi, or one that joins letters.
fn name_goes_on(c: char) -> bool {
    c.is_alphanumeric() || unicode_ident::is_xid_continue(c) || matches!(c, '\u{200c}' | '\u{200d}')
}

impl<'s, S: Sort> Scanner<'s, S> {
    /// Before the first character of `text`, a byte order mark left out.
    pub fn new(text: &'s str) -> Self {
        Scanner {
            text,
            src: text.as_bytes(),
            at: if text.starts_with('\u{feff}') { 3 } else { 0 },
            out: Tokens {
                all: Vec::with_capacity(text.len() / 5 + 8),
                lines: vec![0],
                comments: vec![],
            },
        }
    }

    pub fn rest(&self) -> &'s [u8] {
        self.src.get(self.at..).unwrap_or(&[])
    }

    /// The byte `ahead` of this one, 0 past the end.
    pub fn peek(&self, ahead: usize) -> u8 {
        self.src.get(self.at + ahead).copied().unwrap_or(0)
    }

    pub fn character(&self) -> Option<char> {
        self.text.get(self.at..)?.chars().next()
    }

    pub fn push(&mut self, kind: S, start: usize) {
        self.out.all.push(Token {
            kind,
            start: start as u32,
            end: self.at as u32,
        });
    }

    /// Goes to the end of the line.
    pub fn line_end(&mut self) {
        let left = self.src.len() - self.at;
        self.at += memchr::memchr(b'\n', self.rest()).unwrap_or(left);
    }

    pub fn newline(&mut self) {
        self.at += 1;
        self.out.lines.push(self.at as u32);
    }

    /// Notes the lines that begin in what was read since `from`.
    pub fn note_lines(&mut self, from: usize) {
        for i in memchr::memchr_iter(b'\n', &self.src[from..self.at]) {
            self.out.lines.push((from + i + 1) as u32);
        }
    }

    /// Notes the comment that began at `start`.
    pub fn comment(&mut self, start: usize) {
        self.out.comments.push((start as u32, self.at as u32));
    }

    /// Goes past the letters and digits of a name.
    pub fn name(&mut self) {
        loop {
            while self.peek(0) == b'_' || self.peek(0).is_ascii_alphanumeric() {
                self.at += 1;
            }
            if self.peek(0) < 0x80 {
                return;
            }
            match self.character() {
                Some(c) if name_goes_on(c) => self.at += c.len_utf8(),
                _ => return,
            }
        }
    }

    /// Goes past digits and the `_` between them.
    pub fn digits(&mut self) {
        while self.peek(0).is_ascii_digit() || self.peek(0) == b'_' {
            self.at += 1;
        }
    }

    /// Goes past `quote`, here or further on, where a backslash hides what it stands before.
    pub fn quoted(&mut self, quote: u8, start: usize) -> Result<(), u32> {
        loop {
            let i = memchr::memchr2(quote, b'\\', self.rest()).ok_or(start as u32)?;
            self.at += i + 1;
            if self.src[self.at - 1] == quote {
                return Ok(());
            }
            self.at = (self.at + 1).min(self.src.len());
        }
    }

    /// Forgets all tokens but the first `keep`, to read again from offset `to`.
    pub fn rewind(&mut self, keep: usize, to: u32) {
        self.at = to as usize;
        self.out.all.truncate(keep);
        while self.out.lines.last().is_some_and(|&l| l > to) {
            self.out.lines.pop();
        }
        while self.out.comments.last().is_some_and(|c| c.0 >= to) {
            self.out.comments.pop();
        }
    }

    /// Ends the tokens.
    pub fn finish(mut self) -> Tokens<S> {
        self.push(S::EOF, self.at);
        self.out
    }
}
