//! Whether what the statements of a rules directory say of rules is about rules there are. A slip
//! in a name would otherwise leave a rule that finds nothing, without a word.

use crate::rules::rule_id;
use grasp_engine::syntax::{Ast, Rule};
use std::collections::BTreeMap;

/// What can be said of a rule or of advice, and what only of a rule.
const OF_EITHER: [&str; 4] = ["title", "why", "fix", "applies"];
const OF_RULES: [&str; 5] = ["on_unknown", "scope", "violation", "unknown", "exemplar"];

/// Each rule's severity, and where it was given.
#[derive(Default)]
pub struct Declared<'r> {
    rules: BTreeMap<&'r str, (&'r Ast, String)>,
    advice: Vec<&'r str>,
    /// Some rule is made up by a statement: which there are is known only later.
    open: bool,
    /// The branch that work is merged into.
    pub base_branch: Option<&'r str>,
}

fn quoted(t: Option<&Ast>) -> Option<&str> {
    match t {
        Some(Ast::Str(id)) => Some(id),
        _ => None,
    }
}

/// Whether git takes `name` for a branch (see `git check-ref-format`): any other would be read as
/// an option, or as a commit near one.
fn is_branch(name: &str) -> bool {
    let bad = |c: char| c.is_ascii_control() || " ~^:?*[\\".contains(c);
    let part = |p: &str| !p.is_empty() && !p.starts_with('.') && !p.ends_with(".lock");
    let whole = name != "HEAD" && !name.starts_with('-') && !name.ends_with('.');
    whole
        && !["..", "@{"].iter().any(|s| name.contains(s))
        && !name.contains(bad)
        && name.split('/').all(part)
}

impl<'r> Declared<'r> {
    /// Take note of `r`, which is at `place`.
    pub fn note(&mut self, r: &'r Rule, place: &str, errors: &mut Vec<String>) {
        let args = &r.head.args;
        match (&*r.head.name, args.as_slice()) {
            ("rule", [_, severity]) => match rule_id(r).filter(|_| r.body.is_empty()) {
                Some(id) => {
                    let before = self.rules.entry(id);
                    let (first, at) = before.or_insert_with(|| (severity, place.into()));
                    if *first != severity {
                        let e = format!("{place}: rule \"{id}\" has another severity at {at}");
                        errors.push(e);
                    }
                }
                None => self.open = true,
            },
            ("advice", [Ast::Str(id)]) if r.body.is_empty() => self.advice.push(id),
            ("advice", [_]) => self.open = true,
            ("base_branch", [Ast::Str(name)]) if r.body.is_empty() && is_branch(name) => {
                let first = *self.base_branch.get_or_insert(name);
                if first != name {
                    let e = format!("{place}: base_branch is `{first}` already, not `{name}`");
                    errors.push(e);
                }
            }
            ("base_branch", [_]) => errors.push(format!(
                "{place}: base_branch takes one quoted branch name and no body"
            )),
            ("on_unknown", [_, Ast::Const(says) | Ast::Str(says)])
                if !["block", "report"].contains(&&**says) =>
            {
                let e = format!("{place}: on_unknown takes block or report, not `{says}`");
                errors.push(e);
            }
            _ => {}
        }
    }

    /// Whether `r`, which is at `place`, is about something that is declared.
    pub fn check(&self, r: &Rule, place: &str, errors: &mut Vec<String>) {
        let name = &*r.head.name;
        let either = OF_EITHER.contains(&name);
        if self.open || !either && !OF_RULES.contains(&name) {
            return;
        }
        let Some(id) = quoted(r.head.args.first()) else {
            return;
        };
        if self.rules.contains_key(id) || either && self.advice.contains(&id) {
            return;
        }
        errors.push(match self.advice.contains(&id) {
            true => format!("{place}: \"{id}\" is advice, which has no {name}"),
            false => format!("{place}: {name} is about \"{id}\", which no rule(..) declares"),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_branch_is_what_git_takes_for_one() {
        for name in [
            "dev",
            "release/1.x",
            "a-b",
            "@",
            "@a",
            "a@b",
            "a.b",
            "a,b",
            "é",
        ] {
            assert!(is_branch(name), "{name}");
        }
        for name in [
            "", "-a", "--all", "HEAD", "dev~1", "dev^", "a..b", "a@{1}", "a b", "a:b", "a?", "a*",
            "a[b", "a\\b", "a\u{7f}", "/a", "a/", "a//b", "a.", ".a", "a/.b", "a.lock", "a.lock/b",
        ] {
            assert!(!is_branch(name), "{name}");
        }
    }
}
