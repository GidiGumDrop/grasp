//! The characters of a rule as words, numbers and strings, which `read` puts together.

use crate::syntax::Res;

/// Minus signs before one number: many more than anyone writes.
const SIGNS: usize = 100;

pub(crate) struct P<'a> {
    pub s: &'a [u8],
    pub i: usize,
    pub seen: (usize, usize), // the last rule's place and line
    /// Brackets open around this place, and operators read in this statement.
    pub open: usize,
    pub operators: usize,
}

impl<'a> P<'a> {
    pub fn new(text: &'a str) -> Self {
        P {
            s: text.as_bytes(),
            i: 0,
            seen: (0, 1),
            open: 0,
            operators: 0,
        }
    }

    pub fn line(&self) -> usize {
        let (at, line) = self.seen;
        let end = self.i.min(self.s.len());
        line + self.s[at..end].iter().filter(|&&c| c == b'\n').count()
    }

    pub fn err<T>(&self, m: &str) -> Res<T> {
        Err(format!("line {}: {m}", self.line()))
    }

    pub fn ws(&mut self) -> Res<()> {
        loop {
            while self.s.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
                self.i += 1;
            }
            if self.s[self.i..].starts_with(b"%*") {
                match self.s[self.i + 2..].windows(2).position(|w| w == b"*%") {
                    Some(n) => self.i += n + 4,
                    None => return self.err("unterminated comment"),
                }
            } else if self.s.get(self.i) == Some(&b'%') {
                while self.s.get(self.i).is_some_and(|&c| c != b'\n') {
                    self.i += 1;
                }
            } else {
                return Ok(());
            }
        }
    }

    pub fn eat(&mut self, t: &str) -> Res<bool> {
        self.ws()?;
        let hit = self.s[self.i..].starts_with(t.as_bytes());
        if hit {
            self.i += t.len();
        }
        Ok(hit)
    }

    pub fn word(&mut self) -> &'a str {
        let a = self.i;
        while self
            .s
            .get(self.i)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'\'')
        {
            self.i += 1;
        }
        std::str::from_utf8(&self.s[a..self.i]).expect("ascii")
    }

    pub fn string(&mut self) -> Res<String> {
        let mut out = vec![];
        loop {
            let Some(&c) = self.s.get(self.i) else {
                return self.err("unterminated string");
            };
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).map_err(|e| e.to_string()),
                b'\\' => {
                    let e = self.s.get(self.i).copied();
                    self.i += 1;
                    out.push(match e {
                        Some(b'n') => b'\n',
                        Some(c @ (b'\\' | b'"')) => c,
                        _ => return self.err("invalid escape in string"),
                    });
                }
                c => out.push(c),
            }
        }
    }

    pub fn int(&mut self) -> Res<i64> {
        let mut signs = 0;
        while self.eat("-")? {
            signs += 1;
            if signs > SIGNS {
                return self.err("this statement goes too deep");
            }
        }
        self.ws()?;
        let w = self.word();
        match w.parse::<i64>() {
            Ok(n) if w.bytes().all(|c| c.is_ascii_digit()) => {
                let n = if signs % 2 == 1 { -n } else { n };
                if i32::try_from(n).is_err() {
                    return self.err(&format!("{n} does not fit in 32 bits (clingo's integers)"));
                }
                Ok(n)
            }
            _ if signs > 0 && !w.bytes().next().is_some_and(|c| c.is_ascii_digit()) => {
                self.err("unary minus is only supported on numbers (write `0-X`)")
            }
            _ => self.err(&format!("expected an integer, got `{w}`")),
        }
    }
}
