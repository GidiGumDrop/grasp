//! What words stand for, and where values come from.

use super::Walk;
use super::*;
use crate::words::{literal, unescape, unquote};

/// The operators of `${x..}` that leave the value as it is when there is one.
fn is_default(op: &str) -> bool {
    matches!(op, ":-" | "-" | ":=" | "=" | ":?" | "?" | ":+" | "+")
}

/// The place of the argument that `$1` and the like stand for, from 0.
pub(super) fn argument(name: &str) -> Option<usize> {
    name.parse::<usize>().ok()?.checked_sub(1)
}

/// What `n` gives, if that is all of what it is made of, quotes aside.
pub(super) fn only_part(n: Node<'_>) -> Option<Node<'_>> {
    let mut parts = n.children();
    let part = parts.next()?;
    match (part.kind(), parts.next()) {
        (_, Some(_)) => None,
        (Kind::Double, None) => only_part(part),
        (_, None) => Some(part),
    }
}

/// Whether any of `n` is split into words where it is used: `$x`, not `"$x"`.
pub(super) fn is_split(n: Node) -> bool {
    n.children().any(|p| match p.kind() {
        Kind::Substitution => true,
        Kind::Variable => {
            let op = p.get(Field::Function).map(Node::text);
            match (op, p.get(Field::Value)) {
                // `${x:+"$x"}` is quoted where it matters.
                (Some(":+" | "+"), Some(other)) => is_split(other),
                _ => !is_number(p),
            }
        }
        _ => false,
    })
}

/// Whether a variable is always one word: `$#`, `$?`, `${#x}`.
fn is_number(n: Node) -> bool {
    let name = n.get(Field::Name).map_or("", Node::text);
    let counts = n
        .first()
        .is_some_and(|p| p.text() == "#" && !p.is(Field::Name));
    counts || matches!(name, "#" | "?" | "$" | "!" | "-")
}

impl Walk<'_> {
    pub(super) fn expr(&mut self, n: Node) -> Expr {
        if let Some(text) = literal(n) {
            return Expr::Str(grasp_ir::PyStr::from_utf8(&text));
        }
        match n.kind() {
            Kind::Array => {
                let values = n.children().map(|x| x.get(Field::Value).unwrap_or(x));
                Expr::List(values.map(|x| self.expr(x)).collect())
            }
            Kind::Assign => match n.get(Field::Value) {
                Some(value) => self.expr(value),
                None => Expr::Str(grasp_ir::PyStr::from_utf8("")),
            },
            Kind::Variable => self.variable(n),
            Kind::Substitution => match self.result_of(n) {
                Some((line, site)) => Expr::Call(Box::new(Expr::Unknown), site, line),
                None => Expr::Unknown,
            },
            _ => match only_part(n) {
                Some(part) => self.expr(part),
                None => {
                    // Text with values in it.
                    let mut all = vec![];
                    self.parts_of(n, &mut all);
                    all.push(Expr::Unknown);
                    Expr::Union(all)
                }
            },
        }
    }

    fn parts_of(&mut self, n: Node, out: &mut Vec<Expr>) {
        for part in n.children() {
            match part.kind() {
                Kind::Double => self.parts_of(part, out),
                Kind::Variable | Kind::Substitution => out.push(self.expr(part)),
                _ => {}
            }
        }
    }

    fn variable(&mut self, n: Node) -> Expr {
        let Some(name) = n.get(Field::Name) else {
            return Expr::Unknown;
        };
        let name = Expr::Name(self.names.get(&format!("${}", name.text())));
        let op = n.get(Field::Function).map(Node::text);
        match (op, n.get(Field::Value)) {
            // `${#x}` and `${!x}` are something else than x.
            _ if n.first().is_some_and(|p| !p.is(Field::Name)) => Expr::Unknown,
            (Some(op), Some(other)) if is_default(op) => match op {
                ":+" | "+" => self.expr(other),
                ":?" | "?" => name,
                _ => Expr::Union(vec![name, self.expr(other)]),
            },
            (None, _) => name,
            _ => Expr::Union(vec![name, Expr::Unknown]),
        }
    }

    /// The command whose output a `$(..)` is.
    fn result_of(&mut self, n: Node) -> Option<Site> {
        match n.kind() {
            Kind::Command => {
                let first = n.children().find(|w| w.kind() == Kind::Word)?;
                Some((first.line(), self.sites.of(first)))
            }
            Kind::Bracket | Kind::Arithmetic => None,
            Kind::Substitution
            | Kind::List
            | Kind::Group
            | Kind::Subshell
            | Kind::Pipeline
            | Kind::And
            | Kind::Or
            | Kind::Other => {
                let last = n
                    .children()
                    .filter(|c| !matches!(c.kind(), Kind::Heredoc | Kind::Redirect))
                    .last()?;
                self.result_of(last)
            }
            _ => None,
        }
    }

    /// Reads the variables and commands in a word, or in whatever else has some.
    pub(super) fn expansions(&mut self, n: Node) {
        // Whether `$(cmd)` failed is lost on the command it is an argument of.
        self.expansions_seen(n, Status::Lost);
    }

    /// The same where `status` says who sees how the commands ended.
    pub(super) fn expansions_seen(&mut self, n: Node, status: Status) {
        for part in n.children() {
            match part.kind() {
                Kind::Variable => self.mention(part),
                Kind::Substitution | Kind::Process => {
                    for c in part.children() {
                        self.command(c, status);
                    }
                }
                Kind::Computed => {
                    self.computed(part);
                    self.expansions(part);
                }
                _ => grasp_syntax::deep(|| self.expansions_seen(part, status)),
            }
        }
    }

    fn mention(&mut self, n: Node) {
        if let Some(name) = n.get(Field::Name) {
            let text = name.text();
            if let Some(i) = argument(text)
                && let Some(shifted) = self.function.shifted
            {
                let op = n.get(Field::Function).map_or("", Node::text);
                let slot = self.function.params.entry(i + shifted).or_default();
                slot.1 |= matches!(op, ":-" | "-" | ":+" | "+");
            } else if self.want.has(Want::REFS) && text.starts_with(|c| !char::is_numeric(c)) {
                let expr = Expr::Name(self.names.get(&format!("${text}")));
                self.ir.refs.push(Ref {
                    owner: self.owner,
                    line: n.line(),
                    ctx: "body",
                    param: None,
                    expr,
                    scope: self.owner,
                });
            }
            // `${x:=1}` sets it.
            if matches!(n.get(Field::Function).map(Node::text), Some(":=" | "="))
                && let Some(value) = n.get(Field::Value)
            {
                let value = self.expr(value);
                self.bind_name(name, text, value);
            }
        }
        self.expansions(n);
    }

    /// The names that arithmetic sets.
    pub(super) fn computed(&mut self, n: Node) {
        for name in crate::words::set_by_arithmetic(n.text()) {
            self.bind_name(n, name, Expr::Unknown);
        }
    }

    /// Where the value of a word comes from, and whether as it is.
    pub(super) fn sources(&mut self, n: Node) -> Vec<(String, &'static str)> {
        match n.kind() {
            Kind::Variable => {
                let Some(name) = n.get(Field::Name).map(Node::text) else {
                    return vec![];
                };
                let from = match argument(name) {
                    Some(i) if self.in_function() => {
                        let i = i + self.function.shifted.unwrap_or(0);
                        format!("param({},{i})", quote(&self.names[self.owner]))
                    }
                    Some(_) => return vec![],
                    None => self.place_of(name),
                };
                let whole = n.children().count() == 1;
                let mut out = vec![(from, if whole { "copy" } else { "derived" })];
                if let Some(other) = n.get(Field::Value) {
                    out.extend(self.derived(other));
                }
                out
            }
            Kind::Substitution => {
                let site = self.result_of(n);
                site.map(|s| (format!("result({})", self.at(s)), "copy"))
                    .into_iter()
                    .collect()
            }
            _ => match only_part(n) {
                Some(part) => self.sources(part),
                None => self.derived(n),
            },
        }
    }

    fn derived(&mut self, n: Node) -> Vec<(String, &'static str)> {
        let each = n.children().flat_map(|p| self.sources(p));
        each.map(|(from, _)| (from, "derived")).collect()
    }

    /// The variable `name` as data flow knows it: the function's own, or the script's.
    pub(super) fn place_of(&self, name: &str) -> String {
        let of = match self.function.locals.contains(name) {
            true => self.owner,
            false => self.module,
        };
        format!("local({},{})", quote(&self.names[of]), quote(name))
    }

    /// The text of a word with its quotes gone, expansions as they are written.
    pub(super) fn written(n: Node) -> String {
        match n.kind() {
            Kind::Escaped => unescape(n.text()),
            _ => unquote(n.text()),
        }
    }
}
