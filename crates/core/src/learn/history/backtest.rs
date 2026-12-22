//! Suggested rules run on the history they were learned from: whether they see what was corrected,
//! what they would have stopped since, and what they find today.

use super::choose::{is_enough, is_settled};
use super::mine::{Scratch, left_out};
use super::{Line, Place, Suggestion, rule};
use crate::history::Commit;
use crate::once::{self, Request};
use crate::outcome::{Finding, Outcome};
use crate::rules;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Default, PartialEq)]
pub struct Backtest {
    /// Commits after the first correction that did it again.
    pub again: Vec<usize>,
    /// What the rule finds now.
    pub today: Vec<Line>,
}

/// What each rule finds in one commit.
type Found = BTreeMap<String, Vec<Finding>>;

fn by_rule(outcome: Outcome) -> Found {
    let mut out = Found::new();
    for f in outcome.violations {
        out.entry(f.rule.clone()).or_default().push(f);
    }
    out
}

fn check(scratch: &Scratch, commit: &Commit) -> Result<Found, String> {
    let request: Request = scratch.request(&commit.hash, None);
    Ok(by_rule(once::check(scratch.rules, &request)?))
}

/// Whether the rule finds `p` in the commit before it was corrected, and not in the one after.
fn sees(p: &Place, before: &[Finding], after: &[Finding]) -> bool {
    let at = |f: &&Finding| f.path == p.before.path && f.line == p.before.line;
    let found = before.iter().find(at);
    found.is_some_and(|f| !after.iter().any(|a| a.subject == f.subject))
}

/// What the rules find in each of `commits`, set against what is known of them.
struct Replay<'c> {
    commits: &'c [Commit],
    /// By commit.
    found: Vec<Found>,
}

impl Replay<'_> {
    fn of(&self, id: &str, commit: usize) -> &[Finding] {
        let found = self.found.get(commit).and_then(|f| f.get(id));
        found.map_or(&[], Vec::as_slice)
    }

    /// Keep the places the rule sees, and note what else it finds.
    fn judge(&self, s: &mut Suggestion) {
        let id = s.id.clone();
        s.places
            .retain(|p| sees(p, self.of(&id, p.commit + 1), self.of(&id, p.commit)));
        let first = s.places.iter().map(|p| p.commit).max().unwrap_or(0);
        let more = |i: &usize| self.of(&id, *i).len() > self.of(&id, i + 1).len();
        s.backtest = Backtest {
            again: (0..first.min(self.commits.len())).filter(more).collect(),
            today: self
                .of(&id, 0)
                .iter()
                .map(|f| Line {
                    path: f.path.clone(),
                    line: f.line,
                })
                .collect(),
        };
    }
}

/// Run `candidates` on `commits`, and keep those that hold up.
pub(super) fn run(
    root: &Path,
    commits: &[Commit],
    exclude: &[String],
    mut candidates: Vec<Suggestion>,
) -> Result<Vec<Suggestion>, String> {
    if candidates.is_empty() {
        return Ok(candidates);
    }
    let mut texts: Vec<(String, String)> = candidates
        .iter()
        .map(|s| (format!("{}.lp", s.id), rule::text(s)))
        .collect();
    texts.push(left_out(exclude));
    let rules = rules::validate(texts)?;
    let scratch = Scratch::new(root, &rules, "suggested");
    let found = commits.iter().map(|c| check(&scratch, c));
    let replay = Replay {
        commits,
        found: found.collect::<Result<_, _>>()?,
    };
    for s in &mut candidates {
        replay.judge(s);
    }
    candidates.retain(|s| {
        is_enough(&s.places, s.is_explained()) && is_settled(s.backtest.today.len(), s.places.len())
    });
    Ok(candidates)
}
