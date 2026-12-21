//! Expand ground terms and small Clingo pools in rule bodies into concrete argument patterns.

use crate::rules::Pattern;
use grasp_engine::syntax::Ast;
use grasp_link::q;

fn constant(t: &Ast) -> Option<String> {
    match t {
        Ast::Str(s) => Some(q(s)),
        Ast::Int(n) => Some(n.to_string()),
        Ast::Const(c) => Some(c.clone()),
        Ast::Fun(name, xs) => {
            let mut out = String::with_capacity(name.len() + 2 + xs.len() * 8);
            out.push_str(name);
            out.push('(');
            for (i, x) in xs.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&constant(x)?);
            }
            out.push(')');
            Some(out)
        }
        _ => None,
    }
}

/// Expand ground terms and small `Pool`s into pattern alternatives (capped to avoid blowup).
fn constant_alts(t: &Ast) -> Vec<Option<String>> {
    match t {
        Ast::Pool(xs) if xs.len() <= 8 => {
            let mut out = Vec::with_capacity(xs.len());
            for x in xs {
                match constant(x) {
                    Some(c) => out.push(Some(c)),
                    None => return vec![None],
                }
            }
            if out.is_empty() { vec![None] } else { out }
        }
        Ast::Fun(name, xs) => {
            let mut parts: Vec<Vec<String>> = vec![vec![]];
            for x in xs {
                let alts = constant_alts(x);
                if alts.iter().any(Option::is_none) || parts.len() * alts.len() > 16 {
                    return vec![None];
                }
                let mut next = Vec::with_capacity(parts.len() * alts.len());
                for p in &parts {
                    for a in &alts {
                        let Some(val) = a else {
                            return vec![None];
                        };
                        let mut np = p.clone();
                        np.push(val.clone());
                        next.push(np);
                    }
                }
                parts = next;
            }
            parts
                .into_iter()
                .map(|ps| Some(format!("{name}({})", ps.join(","))))
                .collect()
        }
        _ => vec![constant(t)],
    }
}

pub(crate) fn expand_pattern(args: &[Ast]) -> Vec<Pattern> {
    let mut rows: Vec<Pattern> = vec![Vec::with_capacity(args.len())];
    for a in args {
        let alts = constant_alts(a);
        if rows.len() * alts.len() > 16 {
            for r in &mut rows {
                r.push(None);
            }
        } else {
            let mut next = Vec::with_capacity(rows.len() * alts.len());
            for r in &rows {
                for alt in &alts {
                    let mut nr = r.clone();
                    nr.push(alt.clone());
                    next.push(nr);
                }
            }
            rows = next;
        }
    }
    rows
}

pub(crate) fn constant_one(t: &Ast) -> Option<String> {
    constant(t)
}
