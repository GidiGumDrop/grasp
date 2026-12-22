//! What parsing any language by hand shares: where the parser stands among the tokens, and
//! the nodes it has made.

use crate::scan::{Scanner, Sort, Token, Tokens};
use crate::tree::{Builder, Field, Saved, Tree, line_of};
use std::ops::DerefMut;

/// The source stopped making sense at the token the parser stands on.
pub struct Stuck;
pub type Parsed<R = ()> = Result<R, Stuck>;

/// Where a node begins: the nodes finished before it, and its first token's offset.
#[derive(Clone, Copy)]
pub struct Open {
    mark: usize,
    pub start: u32,
}

pub struct Cursor<'s, S, K> {
    pub text: &'s str,
    scan: Scanner<'s, S>,
    pub at: usize,
    pub b: Builder<K>,
}

impl<'s, S: Sort, K: Copy + PartialEq> Cursor<'s, S, K> {
    /// At the first of `tokens`; `filler` is any kind of node.
    pub fn new(text: &'s str, tokens: Tokens<S>, filler: K) -> Self {
        let mut scan = Scanner::new(text);
        scan.at = text.len();
        let room = tokens.all.len() * 3 / 4;
        scan.out = tokens;
        Cursor {
            text,
            b: Builder::new(filler, room),
            scan,
            at: 0,
        }
    }

    /// Before the first token of `text`, in a language that reads them as the parser asks.
    pub fn over(text: &'s str, filler: K) -> Self {
        let mut scan = Scanner::new(text);
        S::more(&mut scan);
        Cursor {
            text,
            b: Builder::new(filler, text.len() / 16),
            scan,
            at: 0,
        }
    }

    /// The tree of all that was read, under one node of `kind`.
    pub fn finish(mut self, kind: K) -> Tree<'s, K> {
        self.b.close(kind, 0, 0, self.text.len() as u32);
        self.b
            .finish(self.text, self.scan.out.lines, self.scan.out.comments)
    }

    /// The line the parser stands on.
    pub fn line(&self) -> u32 {
        line_of(&self.scan.out.lines, self.tok(0).start)
    }

    // -- tokens ---------------------------------------------------------------------

    /// The token `ahead` of this one; the last one stands for all after it.
    pub fn tok(&self, ahead: usize) -> Token<S> {
        let toks = &self.scan.out.all;
        toks[(self.at + ahead).min(toks.len() - 1)]
    }

    pub fn kind(&self) -> S {
        self.tok(0).kind
    }

    pub fn peek(&self, ahead: usize) -> S {
        self.tok(ahead).kind
    }

    /// The name `ahead`, or nothing.
    pub fn word(&self, ahead: usize) -> &'s str {
        self.name_of(self.tok(ahead))
    }

    /// The name just read, or nothing.
    pub fn last_word(&self) -> &'s str {
        self.before().map_or("", |t| self.name_of(t))
    }

    fn before(&self) -> Option<Token<S>> {
        self.scan.out.all.get(self.at.checked_sub(1)?).copied()
    }

    fn name_of(&self, t: Token<S>) -> &'s str {
        if t.kind != S::NAME {
            return "";
        }
        self.text
            .get(t.start as usize..t.end as usize)
            .unwrap_or("")
    }

    /// Whether the token `ahead` and the one after it are these two, and touch.
    pub fn pair(&self, ahead: usize, a: S, b: S) -> bool {
        let (x, y) = (self.tok(ahead), self.tok(ahead + 1));
        x.kind == a && y.kind == b && x.start + 1 == y.start
    }

    pub fn bump(&mut self) {
        self.at += 1;
        if self.at >= self.scan.out.all.len() {
            S::more(&mut self.scan);
        }
    }

    pub fn eat(&mut self, k: S) -> bool {
        let here = self.kind() == k;
        if here {
            self.bump();
        }
        here
    }

    pub fn eat_word(&mut self, w: &str) -> bool {
        let here = self.word(0) == w;
        if here {
            self.bump();
        }
        here
    }

    pub fn expect(&mut self, k: S) -> Parsed {
        if self.eat(k) { Ok(()) } else { Err(Stuck) }
    }

    /// Goes past the bracket that closes the one here.
    pub fn skip_brackets(&mut self) -> Parsed {
        let t = self.tok(0);
        if !t.kind.opens() {
            return Err(Stuck);
        }
        self.at = t.end as usize + 1;
        Ok(())
    }

    /// The kind of the token `ahead`, which is read if it has not been.
    pub fn look(&mut self, ahead: usize) -> S {
        while self.scan.out.all.len() <= self.at + ahead && self.tok(ahead).kind != S::EOF {
            S::more(&mut self.scan);
        }
        self.peek(ahead)
    }

    /// Whether the token `ahead`, one that was read, begins a line.
    pub fn begins_line(&self, ahead: usize) -> bool {
        let Some(i) = (self.at + ahead).checked_sub(1) else {
            return true;
        };
        let toks = &self.scan.out.all;
        let (Some(a), Some(b)) = (toks.get(i), toks.get(i + 1)) else {
            return false;
        };
        let between = self.text.as_bytes().get(a.end as usize..b.start as usize);
        between.is_some_and(|b| b.contains(&b'\n'))
    }

    /// Reads the token here again, as what `read` takes it for.
    pub fn reread(&mut self, read: impl FnOnce(&mut Scanner<'s, S>)) {
        let start = self.tok(0).start;
        self.scan.rewind(self.at, start);
        read(&mut self.scan);
    }

    /// Goes past the token here, to what `read` makes of the text after it.
    pub fn bump_into(&mut self, read: impl FnOnce(&mut Scanner<'s, S>)) {
        let end = self.tok(0).end;
        self.at += 1;
        self.scan.rewind(self.at, end);
        read(&mut self.scan);
    }

    // -- nodes ----------------------------------------------------------------------

    pub fn open(&self) -> Open {
        Open {
            mark: self.b.mark(),
            start: self.tok(0).start,
        }
    }

    /// Where the token before this one ends.
    fn end(&self) -> u32 {
        match self.before() {
            None => 0,
            Some(t) if t.kind.opens() => t.start + 1,
            Some(t) => t.end,
        }
    }

    /// Finishes a node of `kind` over everything since `open`.
    pub fn close(&mut self, kind: K, open: Open) {
        let end = self.end();
        self.b.close(kind, open.mark, open.start, end);
    }

    /// The token here as a node.
    pub fn leaf(&mut self, kind: K) {
        let open = self.open();
        self.bump();
        self.close(kind, open);
    }

    /// Says what the node finished last is to the one that will hold it.
    pub fn field(&mut self, field: Field) {
        self.b.field(field);
    }

    // -- reading ahead --------------------------------------------------------------

    pub fn save(&self) -> (usize, Saved) {
        (self.at, self.b.save())
    }

    pub fn restore(&mut self, (at, saved): (usize, Saved)) {
        self.at = at;
        self.b.restore(saved);
    }
}

/// Reads `one` and a `comma` between, up to the bracket `close`, and goes past it. `p` is a
/// language's parser, over its cursor.
pub fn list<'s, S: Sort + 's, K: Copy + PartialEq + 's, P>(
    p: &mut P,
    comma: S,
    close: S,
    mut one: impl FnMut(&mut P) -> Parsed,
) -> Parsed
where
    P: DerefMut<Target = Cursor<'s, S, K>>,
{
    while !p.eat(close) {
        one(p)?;
        if !p.eat(comma) {
            return p.expect(close);
        }
    }
    Ok(())
}
