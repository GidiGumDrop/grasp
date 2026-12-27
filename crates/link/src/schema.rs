//! The fact schema contract between extractors and rules, documented in FACTS.md.

use crate::links::name_hash;
use crate::names::clean_str;
use grasp_engine::split::{Kind, Source};
use grasp_ir::{Ir, NameSet, Numbered, Sym};
use std::borrow::Cow;

/// Name and arity of every fact predicate grasp emits.
pub const SCHEMA: [(&str, usize); 63] = [
    ("module", 3),
    ("within", 2),
    ("segment", 2),
    ("parse_error", 1),
    ("def", 4),
    ("named", 2),
    ("member", 2),
    ("base", 2),
    ("param", 3),
    ("param_type", 3),
    ("param_ref", 3),
    ("var_type", 2),
    ("decorated", 2),
    ("imports", 4),
    ("call", 4),
    ("target", 2),
    ("unresolved", 1),
    ("on", 2),
    ("receiver", 2),
    ("arg", 3),
    ("ref", 3),
    ("test", 1),
    ("asserts", 3),
    ("body", 3),
    ("chain", 2),
    ("optional", 2),
    ("value", 2),
    ("alias", 4),
    ("raises", 4),
    ("compares", 4),
    ("access", 5),
    ("mentioned", 1),
    ("word", 2),
    ("last_word", 2),
    ("split", 3),
    ("private", 1),
    ("lines", 2),
    ("import_source", 3),
    ("imports_package", 3),
    ("implements", 2),
    ("visibility", 2),
    ("returns", 2),
    ("field_type", 3),
    ("generated", 1),
    ("reexports", 3),
    ("dispatch", 2),
    ("dynamic", 2),
    ("discarded", 1),
    ("async", 1),
    ("file", 3),
    ("awaited", 1),
    ("catches", 4),
    ("propagates", 2),
    ("skipped", 2),
    ("flow", 3),
    ("route", 3),
    ("request", 3),
    ("binding", 3),
    ("shebang", 2),
    ("redirect", 3),
    ("unquoted", 2),
    ("element", 3),
    ("attribute", 3),
];

/// Predicates produced from call sites.
pub const CALL_FACTS: [&str; 9] = [
    "call",
    "target",
    "unresolved",
    "on",
    "receiver",
    "arg",
    "chain",
    "dispatch",
    "flow",
];

/// What each argument of a fact says about the file it came from, for facts that say anything.
/// Every `at(..)` is a position in the file whose fact it is. A file's facts call their subject
/// by the name `owners` gives for it, be it a definition, its container or a module.
const LOCATED: [(&str, &[Kind]); 61] = {
    use Kind::{At, Free, Name, Owner, Path, Value};
    [
        ("module", &[Owner, Path, Free]),
        ("within", &[Owner, Free]),
        ("segment", &[Owner, Free]),
        ("parse_error", &[Path]),
        ("def", &[Owner, Free, Owner, At]),
        ("named", &[Owner, Name]),
        ("member", &[Owner, Owner]),
        ("base", &[Owner, Free]),
        ("param", &[Owner, Free, Free]),
        ("param_type", &[Owner, Free, Free]),
        ("param_ref", &[Owner, Free, Free]),
        ("var_type", &[Owner, Free]),
        ("decorated", &[Owner, Free]),
        ("imports", &[Owner, Free, At, Free]),
        ("call", &[At, Owner, Free, Free]),
        ("target", &[At, Free]),
        ("unresolved", &[At]),
        ("on", &[At, Free]),
        ("receiver", &[At, Free]),
        ("arg", &[At, Name, Value]),
        ("ref", &[Owner, Free, Free]),
        ("test", &[Owner]),
        ("asserts", &[Owner, Free, Free]),
        ("body", &[Owner, Free, Free]),
        ("chain", &[At, At]),
        ("optional", &[Owner, Free]),
        ("value", &[Owner, Value]),
        ("alias", &[Owner, Name, Free, At]),
        ("raises", &[Owner, Free, At, Free]),
        ("compares", &[Owner, Free, Free, At]),
        ("access", &[Owner, Free, Free, Free, At]),
        ("word", &[Name, Free]),
        ("last_word", &[Name, Free]),
        ("split", &[Name, Free, Free]),
        ("private", &[Name]),
        ("lines", &[Owner, Free]),
        ("import_source", &[Owner, Free, At]),
        ("imports_package", &[Owner, Free, At]),
        ("implements", &[Owner, Free]),
        ("visibility", &[Owner, Free]),
        ("returns", &[Owner, Free]),
        ("field_type", &[Owner, Free, Free]),
        ("generated", &[Owner]),
        ("reexports", &[Owner, Free, Free]),
        ("dispatch", &[At, Free]),
        ("dynamic", &[At, Free]),
        ("discarded", &[At]),
        ("async", &[Owner]),
        ("file", &[Path, Free, Free]),
        ("awaited", &[At]),
        ("catches", &[Owner, Free, At, Free]),
        ("propagates", &[Owner, At]),
        ("skipped", &[Owner, Free]),
        ("route", &[Owner, Free, Free]),
        ("request", &[At, Free, Free]),
        ("mentioned", &[Free]),
        ("shebang", &[Owner, Free]),
        ("redirect", &[At, Free, Value]),
        ("unquoted", &[At, Free]),
        ("element", &[At, Owner, Free]),
        ("attribute", &[At, Free, Value]),
    ]
};

/// Facts that follow from the name they are about: a file gives them for every name it has.
const PURE: [&str; 4] = ["word", "last_word", "split", "private"];

/// How a fact predicate's facts relate to files, or None for a predicate no file gives.
pub fn source(pred: &str, arity: usize) -> Option<Source> {
    SCHEMA.iter().find(|s| **s == (pred, arity))?;
    let located = LOCATED.iter().find(|(p, _)| *p == pred);
    Some(Source {
        kinds: located.map_or_else(|| vec![Kind::Free; arity], |(_, k)| k.to_vec()),
        pure: PURE.contains(&pred),
    })
}

/// Hashes of everything a file's facts have where the kind is `Owner`, sorted. Files that share
/// one have to be evaluated together.
pub fn owners(file: &Numbered) -> Vec<u64> {
    let Numbered { ir, names } = file;
    if ir.error.is_some() {
        return vec![];
    }
    // By the text facts have, which can differ from the IR's.
    let hash = |s: Sym| match clean_str(&names[s]) {
        Cow::Borrowed(_) => names.hash(s),
        Cow::Owned(text) => name_hash(&text),
    };
    let routes = ir.routes.iter().map(|r| name_hash(&clean_str(&r.0)));
    let mut out: Vec<u64> = owned(ir).iter().map(hash).chain(routes).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The names behind them, those of routes aside.
fn owned(ir: &Ir<Sym>) -> NameSet {
    let mut all = NameSet::default();
    all.insert(ir.module);
    all.extend(ir.inline.keys());
    all.extend(ir.defs.iter().flat_map(|d| [d.sym, d.scope]));
    all.extend(ir.bases.keys());
    all.extend(ir.funcs.keys());
    all.extend(ir.decorators.iter().map(|d| d.0));
    all.extend(ir.calls.iter().map(|c| c.owner));
    all.extend(ir.elements.iter().map(|e| e.owner));
    all.extend(ir.refs.iter().map(|r| r.owner));
    all.extend(ir.imports.iter().filter_map(|i| i.module));
    all.extend(ir.tests.iter().map(|t| t.sym));
    all.extend(ir.raises.iter().map(|r| r.owner));
    all.extend(ir.compares.iter().map(|c| c.owner));
    all.extend(ir.access.iter().map(|a| a.owner));
    all.extend(ir.bodies.iter().map(|b| b.sym));
    all.extend(ir.implements.iter().map(|i| i.0));
    all.extend(ir.visibility.iter().map(|v| v.0));
    all.extend(ir.field_types.iter().map(|f| f.0));
    all.extend(ir.reexports.iter().map(|r| r.0));
    all.extend(ir.catches.iter().map(|c| c.owner));
    all.extend(ir.propagates.iter().map(|p| p.0));
    all.extend(ir.skipped.iter().map(|s| s.0));
    all.extend(ir.asyncs.iter().copied());
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argument_kinds_fit_the_schema() {
        for (pred, kinds) in LOCATED {
            assert!(SCHEMA.contains(&(pred, kinds.len())), "{pred}");
        }
        let kinds = |p, n| source(p, n).map(|s| s.kinds);
        assert_eq!(kinds("target", 2), Some(vec![Kind::At, Kind::Free]));
        assert_eq!(kinds("flow", 3), Some(vec![Kind::Free; 3]));
        assert_eq!(kinds("target", 3), None);
        assert_eq!(kinds("mine", 1), None);
        assert!(PURE.iter().all(|p| SCHEMA.iter().any(|(q, _)| p == q)));
    }
}
