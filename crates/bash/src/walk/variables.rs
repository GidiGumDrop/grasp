//! Variables: what sets them, and whose they are.

use super::Walk;
use super::values::{argument, only_part};
use super::*;
use crate::words::literal;

/// How a declaration says a variable is.
#[derive(Clone, Copy, Default)]
pub(super) struct Declared {
    local: bool,
    exported: bool,
    constant: bool,
}

/// Whether the command `name` declares what its arguments name.
pub(super) fn declares(name: &str) -> bool {
    matches!(
        name,
        "local" | "declare" | "typeset" | "export" | "readonly"
    )
}

fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c == '_' || c.is_ascii_alphabetic())
        && text.chars().all(|c| c == '_' || c.is_ascii_alphanumeric())
}

/// The options of a command, and the words after them. `values` are the letters of options that
/// take the next word.
fn operands<'w, 't>(words: &'w [Node<'t>], values: &str) -> (Vec<&'t str>, &'w [Node<'t>]) {
    let (mut options, mut i) = (vec![], 1);
    while let Some(word) = words.get(i).map(|w| w.text()) {
        if !word.starts_with(['-', '+']) || word.len() < 2 {
            break;
        }
        i += 1;
        options.push(word);
        if word == "--" {
            break;
        }
        i += usize::from(word.ends_with(|c| values.contains(c)));
    }
    (options, words.get(i..).unwrap_or_default())
}

impl Walk<'_> {
    /// What a builtin does to variables.
    pub(super) fn effects(&mut self, name: &str, words: &[Node]) {
        match name {
            _ if declares(name) => self.declare(name, words),
            "read" => self.set_all(operands(words, "adinNptu").1),
            "mapfile" | "readarray" => self.set_all(operands(words, "dnOsuCc").1),
            "getopts" => self.set_all(words.get(2..3).unwrap_or_default()),
            "printf" if words.get(1).is_some_and(|w| w.text() == "-v") => {
                self.set_all(words.get(2..3).unwrap_or_default());
            }
            "shift" => {
                let by = match words.get(1) {
                    None => Some(1),
                    Some(n) => n.text().parse().ok(),
                };
                let shifted = self.function.shifted;
                self.function.shifted = shifted.zip(by).map(|(a, b)| a + b);
            }
            _ => {}
        }
        if name == "read"
            && let Some(at) = words.iter().position(|w| w.text().ends_with('a'))
            && words[at].text().starts_with('-')
        {
            self.set_all(words.get(at + 1..at + 2).unwrap_or_default());
        }
    }

    fn set_all(&mut self, names: &[Node]) {
        for n in names {
            if is_name(n.text()) {
                self.bind_name(*n, n.text(), Expr::Unknown);
            }
        }
    }

    fn declare(&mut self, name: &str, words: &[Node]) {
        let (options, rest) = operands(words, "");
        let on = |letter| options.iter().any(|o| has_letter(o, letter));
        let declared = Declared {
            local: self.in_function()
                && (name == "local" || matches!(name, "declare" | "typeset") && !on("g")),
            exported: name == "export" && !on("n") || on("x"),
            constant: name == "readonly" || name != "export" && on("r"),
        };
        if on("f") || on("F") || on("p") {
            if name == "export" {
                for w in rest {
                    let sym = self.names.join(self.module, '.', w.text());
                    self.ir.visibility.push((sym, "public"));
                }
            }
            return;
        }
        for w in rest {
            if w.kind() == Kind::Assign {
                self.assign(*w, declared, Status::Lost);
            } else if is_name(w.text()) {
                self.declare_name(*w, w.text(), declared);
            }
        }
    }

    /// A name declared without a value.
    fn declare_name(&mut self, n: Node, name: &str, how: Declared) {
        if how.local {
            self.function.locals.insert(name.to_string());
            self.bind_name(n, name, Expr::Absent);
            return;
        }
        let sym = self.names.join(self.module, '.', name);
        if !self.defined.contains(&sym) && !(how.exported || how.constant) {
            self.bind_name(n, name, Expr::Absent);
        }
        self.describe(sym, how);
    }

    /// Notes what a declaration says of a global variable that is defined here.
    fn describe(&mut self, sym: Sym, how: Declared) {
        if !self.defined.contains(&sym) {
            return;
        }
        if how.exported && !self.ir.visibility.contains(&(sym, "public")) {
            self.ir.visibility.push((sym, "public"));
        }
        if how.constant
            && let Some(d) = self.ir.defs.iter_mut().find(|d| d.sym == sym)
        {
            d.kind = "constant";
        }
    }

    pub(super) fn assign(&mut self, n: Node, how: Declared, status: Status) {
        let Some(name) = n.get(Field::Name).map(Node::text) else {
            return;
        };
        // What it is set to is worked out before it is set.
        self.expansions_seen(n, status);
        let value = n.get(Field::Value);
        if how.local {
            self.function.locals.insert(name.to_string());
        }
        let given = match value {
            Some(v) => self.expr(v),
            None => Expr::Str(grasp_ir::PyStr::from_utf8("")),
        };
        let before = value.map_or(n.end(), Node::start);
        let between = &self.src[n.start() as usize + name.len()..before as usize];
        let given = match between.starts_with(['[', '+']) {
            // Only a part of it is this.
            true => Expr::Union(vec![given, Expr::Unknown]),
            false => given,
        };
        if let Some(from) = value.and_then(only_part) {
            self.name_argument(from, name);
        }
        self.places
            .set(name, value.filter(|v| v.kind() == Kind::Word));
        if self.want.has(Want::FLOW)
            && let Some(v) = value
        {
            let (to, from) = (self.place_of(name), self.sources(v));
            grasp_syntax::flow::push_flows(&mut self.ir, &to, from);
        }
        self.bind_name(n, name, given);
        if !self.function.locals.contains(name) {
            let sym = self.names.join(self.module, '.', name);
            self.describe(sym, how);
        }
    }

    /// `local name=$1` says what the function calls its first argument.
    fn name_argument(&mut self, from: Node, name: &str) {
        let of = (from.kind() == Kind::Variable).then(|| from.get(Field::Name));
        if let Some(i) = of.flatten().and_then(|n| argument(n.text()))
            && let Some(shifted) = self.function.shifted
            && let Some(slot) = self.function.params.get_mut(&(i + shifted))
            && slot.0.is_none()
        {
            slot.0 = Some(name.to_string());
        }
    }

    /// Notes that something at `n` sets the variable `name`.
    pub(super) fn bind_name(&mut self, n: Node, name: &str, value: Expr) {
        let global = !self.function.locals.contains(name);
        let scope = if global { self.module } else { self.owner };
        let sym = self.names.join(scope, '.', name);
        if global && self.defined.insert(sym) {
            self.def(n, sym, "variable");
        }
        // Functions and variables can have the same name.
        let key = self.names.get(&format!("${name}"));
        self.ir.bind(
            scope,
            key,
            Binding::Var {
                kind: VarKind::Var,
                sym,
                value,
                ann: None,
                scope: self.owner,
            },
        );
    }

    /// The value of a `for` loop's variable is each of its words.
    pub(super) fn bind_loop(&mut self, n: Node, name: Node) {
        let words = n.children().filter(|c| c.is(Field::List));
        let mut values = vec![];
        for w in words {
            values.push(match literal(w) {
                // A pattern stands for files.
                Some(text) if w.text().contains(['*', '?', '{', '[']) && text == w.text() => {
                    Expr::Unknown
                }
                _ => self.expr(w),
            });
        }
        if values.is_empty() {
            values.push(Expr::Unknown);
        }
        self.bind_name(name, name.text(), Expr::Union(values));
    }
}
