//! `grasp history`: what today's rules would have said about the commits that led here.

use crate::check::{Finding, Outcome};
use crate::once::{self, Cache, Request};
use crate::outcome::Texts;
use crate::reads::about_change;
use crate::rules::RuleSet;
use crate::source::{self, Files};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, Instant};

pub struct Commit {
    pub hash: String,
    pub short: String,
    pub when: String,
    pub title: String,
}

/// A commit that broke rules, with what it added.
pub struct Caught {
    pub commit: Commit,
    pub found: Vec<Finding>,
}

#[derive(Default)]
pub struct History {
    /// How many commits were looked at.
    pub looked: usize,
    /// The newest first.
    pub caught: Vec<Caught>,
}

/// Where to look, and how far back.
pub struct Span<'a> {
    pub root: &'a Path,
    pub rules_dir: &'a Path,
    pub commits: usize,
    /// Stop after this long.
    pub time: Option<Duration>,
    /// Keep replay state inside a disposable scan directory.
    pub temporary: bool,
    /// Whether what an earlier run saved may be used.
    pub cached: bool,
}

pub(crate) fn commits(root: &Path, n: usize) -> Result<Vec<Commit>, String> {
    let n = format!("-{n}");
    let args = [
        "log",
        "--first-parent",
        &n,
        "--format=%H%x00%h%x00%cr%x00%s",
    ];
    let log = source::git(root, &args)?;
    let log = String::from_utf8_lossy(&log);
    let commits = log.lines().filter_map(|line| {
        let mut parts = line.split('\0').map(str::to_string);
        Some(Commit {
            hash: parts.next()?,
            short: parts.next()?,
            when: parts.next()?,
            title: parts.next()?,
        })
    });
    Ok(commits.collect())
}

/// How often each rule was broken by what.
type Seen<'f> = BTreeMap<(&'f str, &'f str), usize>;

/// The errors in `now` that were not there before. Those of rules about change, `changes`, are
/// about the commit to begin with.
fn added(now: &Outcome, before: &Outcome, changes: &BTreeSet<String>) -> Vec<Finding> {
    let mut old = Seen::new();
    for f in &before.violations {
        *old.entry((&f.rule, &f.subject)).or_default() += 1;
    }
    let mut out = vec![];
    for f in &now.violations {
        let known = old.get_mut(&(&*f.rule, &*f.subject)).filter(|n| **n > 0);
        let new = match known {
            _ if changes.contains(&*f.rule) => true,
            Some(n) => {
                *n -= 1;
                false
            }
            None => true,
        };
        if new && now.meta(&f.rule).severity == "error" {
            out.push(f.clone());
        }
    }
    out
}

/// Run the rules on each commit of the current branch, the newest first. `step` hears how many
/// were done.
pub fn replay(
    rules: &RuleSet,
    span: &Span,
    step: &mut dyn FnMut(usize, usize),
) -> Result<History, String> {
    let start = Instant::now();
    // Git would fetch the files of each commit from the network, one by one.
    let partial = source::git(span.root, &["config", "--get", "extensions.partialClone"]);
    if span.time.is_some() && partial.is_ok() {
        return Err("a partial clone does not have the files of its history".into());
    }
    let commits = commits(span.root, span.commits.saturating_add(1))?;
    // The first commit of all has nothing to be compared with.
    let total = commits.len().saturating_sub(1);
    let cache = Cache::find(span.root, span.rules_dir).filter(|_| span.cached);
    let cache = cache.map(|c| Cache {
        dir: if span.temporary {
            span.rules_dir.join(".cache")
        } else {
            c.dir
        },
        name: format!("{}-history", c.name),
        ..c
    });
    let check = |head: &str, base: Option<&str>| {
        once::check(
            rules,
            &Request {
                root: span.root,
                head: Some(head),
                base,
                facts: &[],
                scip: &[],
                examples: false,
                cache: cache.clone(),
            },
        )
    };
    let mut out = History::default();
    let mut newer: Option<(Commit, Outcome)> = None;
    let changes = about_change(&rules.parsed);
    let mut commits = commits.into_iter().peekable();
    while let Some(c) = commits.next() {
        let late = span.time.is_some_and(|t| start.elapsed() > t);
        // A history cut short by a shallow clone ends where its files do.
        let Ok(now) = check(&c.hash, commits.peek().map(|p| p.hash.as_str())) else {
            break;
        };
        if let Some((commit, outcome)) = newer.take() {
            let mut found = added(&outcome, &now, &changes);
            out.looked += 1;
            step(out.looked, total);
            if !found.is_empty() {
                quote(span.root, &commit, &c, &mut found);
                out.caught.push(Caught { commit, found });
            }
        }
        if late {
            break;
        }
        newer = Some((c, now));
    }
    if let Some(cache) = &cache {
        cache.clear(rules);
    }
    Ok(out)
}

fn quote(root: &Path, at: &Commit, before: &Commit, found: &mut [Finding]) {
    let texts = Texts {
        root,
        files: &Files::new(),
        disk: false,
        base: None,
        revs: vec![&at.hash, &before.hash],
    };
    texts.quote(found.iter_mut().collect());
}
