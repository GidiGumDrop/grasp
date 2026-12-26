//! Functions of the script that run the command they are given: `as_root() { sudo "$@"; }`.

use super::Walk;
use super::failures::words;
use crate::parse::{Kind, Node};
use crate::runners::{Runs, runs};
use grasp_syntax::tree::Field;
use std::collections::BTreeMap;

/// How many arguments of its own each of them takes before the command.
pub(super) type Wrappers = BTreeMap<String, usize>;

impl Walk<'_> {
    /// What the command called `name` runs, whose words are `words`.
    pub(super) fn runs(&mut self, name: &str, words: &[Node]) -> Runs {
        if let Some(own) = self.wrappers.get(name) {
            let is_command = |w: &Node| w.kind() == Kind::Word && !w.text().starts_with('-');
            return match words.get(1 + own).filter(|w| is_command(w)) {
                Some(_) => Runs::Words(1 + own, words.len()),
                None => Runs::Nothing,
            };
        }
        let texts: Vec<String> = words.iter().map(|w| Self::written(*w)).collect();
        let runs = runs(name, &texts);
        if runs == Runs::Nothing {
            return runs;
        }
        let sym = self.names.join(self.module, '.', name);
        // A function of the script may be called like one of these, and `run` often is.
        if self.ir.defs.iter().any(|d| d.sym == sym) || name == "run" && !self.is_test {
            return Runs::Nothing;
        }
        runs
    }
}

/// Looks through the functions below `n`.
pub(super) fn find(n: Node, out: &mut Wrappers) {
    grasp_syntax::deep(|| {
        for c in n.children() {
            find(c, out);
        }
        if n.kind() != Kind::Function {
            return;
        }
        let (Some(name), Some(body)) = (n.get(Field::Name), n.get(Field::Body)) else {
            return;
        };
        if let Some(own) = given(body, &mut Some(0), out) {
            out.insert(crate::words::unquote(name.text()), own);
        }
    });
}

/// Where in the arguments the command begins that `n` runs. `shifted` counts those that are gone
/// by then: None when that depends.
fn given(n: Node, shifted: &mut Option<usize>, known: &Wrappers) -> Option<usize> {
    grasp_syntax::deep(|| {
        if n.kind() == Kind::Function {
            return None;
        }
        if n.kind() == Kind::Command {
            let texts: Vec<String> = words(n).map(Walk::written).collect();
            if texts.first().is_some_and(|w| w == "shift") {
                let by = texts.get(1).map_or(Some(1), |by| by.parse().ok());
                *shifted = shifted.zip(by).map(|(a, b)| a + b);
            }
            if let Some(skipped) = arguments(&texts, known) {
                return shifted.map(|s| s + skipped);
            }
        }
        let depends = !matches!(n.kind(), Kind::List | Kind::Group | Kind::Command);
        let before = *shifted;
        let found = n.children().find_map(|c| given(c, shifted, known));
        if depends && *shifted != before {
            *shifted = None;
        }
        found
    })
}

/// How many arguments are left out where the command `texts` is `"$@"`, by itself or run by another.
fn arguments(mut texts: &[String], known: &Wrappers) -> Option<usize> {
    loop {
        let first = texts.first()?;
        if first == "$@" || first == "${@}" {
            return Some(0);
        }
        if let Some(from) = first.strip_prefix("${@:") {
            let from: usize = from.strip_suffix('}')?.parse().ok()?;
            return from.checked_sub(1);
        }
        texts = match known.get(first) {
            Some(own) => texts.get(1 + own..)?,
            None => match runs(first, texts) {
                Runs::Words(from, to) => texts.get(from..to)?,
                _ => return None,
            },
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrappers(script: &str) -> Vec<(String, usize)> {
        let mut out = Wrappers::new();
        let tree = crate::parse::parse(script).unwrap_or_else(|_| unreachable!("{script}"));
        find(tree.root(), &mut out);
        out.into_iter().collect()
    }

    #[test]
    fn a_function_that_runs_its_arguments() {
        let own = |script: &str| wrappers(script).first().map(|w| w.1);
        assert_eq!(own("f() { \"$@\"; }"), Some(0));
        assert_eq!(
            own("f() { if a; then \"$@\"; else sudo \"$@\"; fi; }"),
            Some(0)
        );
        assert_eq!(
            own("f() { local n=$1; shift; until \"$@\"; do a; done; }"),
            Some(1)
        );
        assert_eq!(own("f() { shift 2; x=$(nice -n 5 \"$@\") || a; }"), Some(2));
        assert_eq!(own("f() { log \"$1\"; \"${@:2}\"; }"), Some(1));
        // Who can say how many are left?
        assert_eq!(own("f() { [ -n \"$1\" ] && shift; \"$@\"; }"), None);
        assert_eq!(own("f() { echo \"$@\"; g() { :; }; }"), None);
    }

    #[test]
    fn one_that_runs_another() {
        let script = "f() { \"$@\"; }\ng() { shift; f sudo \"$@\"; }\nh() { h \"$@\"; }\n";
        assert_eq!(wrappers(script), [("f".into(), 0), ("g".into(), 1)]);
    }
}
