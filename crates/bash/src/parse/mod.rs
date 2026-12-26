//! Shell source to a tree. What a character means depends on everything before it (quotes,
//! `$(..)`, a heredoc that is still to come), so there are no tokens: the parser reads the text
//! itself. It takes every script `bash -n` takes, and is lenient about what only a shell needs to
//! refuse.

mod commands;
mod compound;
mod expansions;
mod text;
mod words;

use grasp_syntax::tree::{Builder, Field, Tree, line_at};

pub type Node<'t> = grasp_syntax::tree::Node<'t, Kind>;

/// Kinds the extractor tells apart; everything else that holds something is `Other`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    Other,
    /// Commands one after another.
    List,
    // What joins commands.
    And,
    Or,
    Not,
    Pipeline,
    Background,
    // Commands.
    Command,
    Subshell,
    Group,
    If,
    Loop,
    /// `for x in ..` and `select x in ..`.
    For,
    Case,
    CaseItem,
    Function,
    /// `@test "it works" { .. }` of a Bats file.
    BatsTest,
    /// `[[ .. ]]`
    Bracket,
    /// `(( .. ))`
    Arithmetic,
    // Parts of a command.
    /// `x=1`, `x+=1`, `x[1]=2`, `x=(a b)`.
    Assign,
    Array,
    Word,
    Redirect,
    /// The lines a `<<` reads.
    Heredoc,
    Name,
    Operator,
    // Parts of a word.
    Plain,
    /// `'..'`
    Single,
    /// `$'..'`
    Escaped,
    /// `".."`
    Double,
    /// `$x` and `${x..}`
    Variable,
    /// `$(..)` and `` `..` ``
    Substitution,
    /// `<(..)` and `>(..)`
    Process,
    /// `$((..))` and `$[..]`
    Computed,
}

/// The source cannot go on like this.
pub(crate) struct Stuck;
pub(crate) type Parsed = Result<(), Stuck>;

/// A heredoc whose lines begin after the next line break.
struct Pending {
    /// The line that ends it.
    ends: String,
    /// `<<-`: tabs before a line do not count.
    tabs: bool,
    /// Whether `$x` in it is just text.
    literal: bool,
}

struct Parser<'s> {
    text: &'s str,
    src: &'s [u8],
    pos: usize,
    /// Where the part ends that is being read.
    end: usize,
    out: Builder<Kind>,
    comments: Vec<(u32, u32)>,
    heredocs: Vec<Pending>,
    /// How many lists it is in, and how many `$(..)`.
    lists: usize,
    substitutions: usize,
    /// Where the last `exit` that ends the script is over.
    ended: Option<usize>,
}

/// The tree of `text`, or the line of its first syntax error.
pub fn parse(text: &str) -> Result<Tree<'_, Kind>, u32> {
    part(text, 0, text.len())
}

/// The tree of a part of `text`: a script written inside another.
pub fn part(text: &str, start: usize, end: usize) -> Result<Tree<'_, Kind>, u32> {
    let mut p = Parser {
        text,
        src: text.as_bytes(),
        pos: start,
        end,
        out: Builder::new(Kind::Other, (end - start) / 4),
        comments: vec![],
        heredocs: vec![],
        lists: 0,
        substitutions: 0,
        ended: None,
    };
    if p.list().is_err() || !p.done() {
        // After a script has ended there may be anything, such as an archive it unpacks.
        return match p.ended.filter(|&at| at < end) {
            Some(at) => part(text, start, at),
            None => Err(line_at(text, p.pos as u32)),
        };
    }
    let breaks = text.bytes().enumerate().filter(|(_, b)| *b == b'\n');
    let lines = std::iter::once(0).chain(breaks.map(|(i, _)| i as u32 + 1));
    p.comments.sort_unstable();
    p.comments.dedup();
    Ok(p.out.finish(text, lines.collect(), p.comments))
}

impl Parser<'_> {
    fn at(&self, ahead: usize) -> u8 {
        match self.pos + ahead < self.end {
            true => self.src[self.pos + ahead],
            false => 0,
        }
    }

    fn done(&self) -> bool {
        self.pos >= self.end
    }

    fn eat(&mut self, text: &str) -> bool {
        let found = self.src[self.pos..self.end].starts_with(text.as_bytes());
        if found {
            self.pos += text.len();
        }
        found
    }

    fn expect(&mut self, text: &str) -> Parsed {
        match self.eat(text) {
            true => Ok(()),
            false => Err(Stuck),
        }
    }

    fn leaf(&mut self, kind: Kind, start: usize) {
        self.out.leaf(kind, start as u32, self.pos as u32);
    }

    fn close(&mut self, kind: Kind, mark: usize, start: usize) {
        self.out.close(kind, mark, start as u32, self.pos as u32);
    }

    fn field(&mut self, field: Field) {
        self.out.field(field);
    }

    /// Reads what is between two offsets with `f`, and goes back to where it was.
    fn within<R>(&mut self, start: usize, end: usize, f: impl FnOnce(&mut Self) -> R) -> R {
        let before = (self.pos, self.end);
        let waiting = std::mem::take(&mut self.heredocs);
        (self.pos, self.end) = (start, end);
        let r = f(self);
        (self.pos, self.end) = before;
        self.heredocs = waiting;
        r
    }
}

#[cfg(test)]
mod tests;
