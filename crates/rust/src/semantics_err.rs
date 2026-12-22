//! Error match-arm classification for Rust semantic extraction.

use crate::parse::{Kind, Node};
use grasp_syntax::tree::Field;

pub(super) fn is_err_pattern(p: Node) -> bool {
    match p.kind() {
        Kind::MatchPattern => p.first().is_some_and(|inner| is_err_pattern(inner)),
        Kind::OrPattern => p.children().any(|k| is_err_pattern(k)),
        Kind::TupleStructPattern => p.get(Field::Type).is_some_and(|t| {
            let s = t.text();
            s == "Err" || s.ends_with("::Err")
        }),
        _ => false,
    }
}

pub(super) fn err_arm_how(v: Node) -> &'static str {
    let is_empty_block = v.kind() == Kind::Block && v.first().is_none();
    if is_empty_block || v.kind() == Kind::Unit {
        match v.is_explained() {
            false => "swallows",
            true => "explained",
        }
    } else if has_err_reraise(v) {
        "reraises"
    } else {
        "handles"
    }
}

fn has_err_reraise(n: Node) -> bool {
    if n.kind() == Kind::Return && n.text().contains("Err") {
        return true;
    }
    if n.kind() == Kind::MacroCall && n.get(Field::Name).is_some_and(|m| m.text() == "panic") {
        return true;
    }
    if matches!(n.kind(), Kind::Str | Kind::RawStr | Kind::Closure) {
        return false;
    }
    n.children().any(|k| has_err_reraise(k))
}
