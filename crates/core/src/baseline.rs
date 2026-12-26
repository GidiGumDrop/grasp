//! The baseline: findings accepted when grasp was adopted, so only new ones count.

use crate::check::Finding;
use crate::cli::Failure;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;

pub type Counter = BTreeMap<(String, String, String), i64>;

pub const BASELINE_HEAD: &str = "% Accepted baseline findings. Written by `grasp baseline`; keep outside the agent's write scope.\n";

pub fn count(findings: &[Finding]) -> Counter {
    let mut c = Counter::new();
    for f in findings {
        *c.entry(f.key()).or_default() += 1;
    }
    c
}

/// What one of the two accepts. What both have is the same finding, not two.
pub fn either(mut a: Counter, b: &Counter) -> Counter {
    for (key, n) in b {
        let have = a.entry(key.clone()).or_default();
        *have = (*have).max(*n);
    }
    a
}

pub fn to_baseline(violations: &[Finding], unknowns: &[Finding]) -> String {
    let mut out = BASELINE_HEAD.to_string();
    for (name, fs) in [("baseline", violations), ("baseline_unknown", unknowns)] {
        for ((r, s, sn), n) in count(fs) {
            let q = grasp_link::q;
            out.push_str(&format!("{name}({},{},{},{n}).\n", q(&r), q(&s), q(&sn)));
        }
    }
    out
}

/// (accepted violations, accepted unknowns). Kept apart: an accepted unknown that turns out to
/// be a violation is new.
pub fn read_baseline(text: &str) -> Result<(Counter, Counter), String> {
    use grasp_engine::syntax::Ast;
    let (mut found, mut unknown) = (Counter::new(), Counter::new());
    for r in grasp_engine::read::parse(text)? {
        let name = r.head.name.as_str();
        let bad = || {
            format!(
                "baseline line {}: expected baseline(Rule, Subject, Snippet, Count)",
                r.line
            )
        };
        let into = match name {
            "baseline" => &mut found,
            "baseline_unknown" => &mut unknown,
            _ => return Err(bad()),
        };
        match r.head.args.as_slice() {
            [Ast::Str(a), Ast::Str(b), Ast::Str(c), Ast::Int(n)] if r.body.is_empty() => {
                *into.entry((a.clone(), b.clone(), c.clone())).or_insert(0) += *n;
            }
            _ => return Err(bad()),
        }
    }
    Ok((found, unknown))
}

/// The baseline in `file`, empty when there is none unless it was `asked` for. One that cannot be
/// read is an error: every finding in it would look new.
pub fn load(file: &Path, asked: bool) -> Result<(Counter, Counter), Failure> {
    match std::fs::read_to_string(file) {
        Ok(text) => read_baseline(&text).map_err(Failure::Rules),
        Err(e) if e.kind() == ErrorKind::NotFound && !asked => Ok(Default::default()),
        Err(e) => {
            let e = format!("cannot read the baseline {}: {e}", file.display());
            Err(Failure::Other(e))
        }
    }
}

/// (new findings, number accepted, number of baseline entries now fixed).
pub fn ratchet(findings: &[Finding], baseline: &Counter) -> (Vec<Finding>, usize, i64) {
    let mut left = baseline.clone();
    let mut new = vec![];
    for f in findings {
        match left.get_mut(&f.key()) {
            Some(n) if *n > 0 => *n -= 1,
            _ => new.push(f.clone()),
        }
    }
    let accepted = findings.len() - new.len();
    (new, accepted, left.values().filter(|&&n| n > 0).sum())
}
