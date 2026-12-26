//! One check in one pass: the rules' per-file part over each revision's files, then what is
//! left of the rules over the rows that gives.

use crate::args::ArgReads;
use crate::check::{load_external, tests};
use crate::external::ExternalData;
use crate::outcome::{Outcome, Texts, read, show};
use crate::pipeline::{self, Done, Place, Side, Tree};
use crate::reads::{Uses, about_change, reads, with_base};
use crate::rules::RuleSet;
use crate::source::Files;
use grasp_engine::Engine;
use grasp_engine::demand::{Input, Units};
use grasp_engine::live::live;
use grasp_engine::split::{Local, Split, split};
use grasp_ir::Want;
use grasp_link::links::name_hash;
use grasp_link::source;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// What to check, and with what beside the rules.
pub struct Request<'a> {
    pub root: &'a Path,
    /// The revision to check, or None for the working tree. Its findings do not quote their
    /// lines.
    pub head: Option<&'a str>,
    pub base: Option<&'a str>,
    pub facts: &'a [PathBuf],
    pub scip: &'a [PathBuf],
    /// Also find where compliant code is, for `grasp spec`.
    pub examples: bool,
    pub cache: Option<Cache>,
}

/// Where a check keeps what the next one can reuse.
#[derive(Clone, Debug, PartialEq)]
pub struct Cache {
    pub dir: PathBuf,
    /// Tells this repository and its rules from others in `dir`.
    pub name: String,
    /// The build of grasp: another one's results are not reused.
    pub build: String,
}

/// What states are kept for: the base revision, a check, and a spec, which wants more facts.
/// With a base revision there are more rules to evaluate.
const SIDES: [&str; 5] = ["base", "check", "spec", "check-changes", "spec-changes"];

fn side(examples: bool, base: bool) -> &'static str {
    SIDES[1 + usize::from(examples) + 2 * usize::from(base)]
}

/// The relations an outcome is read from, facts about source files aside.
const OUTPUTS: [(&str, usize); 10] = [
    ("rule", 2),
    ("advice", 1),
    ("title", 2),
    ("why", 2),
    ("fix", 2),
    ("applies", 2),
    ("on_unknown", 2),
    ("scope", 2),
    ("violation", 3),
    ("unknown", 3),
];

/// What `grasp spec` reads as well, to show compliant code.
const EXAMPLES: [(&str, usize); 2] = [("exemplar", 2), ("def", 4)];

/// Relations with this few rows are read whole: looking for what they are joined with would
/// cost more.
const SMALL: u64 = 1000;

fn outputs(examples: bool) -> Vec<(String, usize)> {
    let more = if examples { &EXAMPLES[..] } else { &[] };
    let all = OUTPUTS.iter().chain(more);
    all.map(|(p, n)| (p.to_string(), *n)).collect()
}

/// The rules in parts, without those that need a base revision when there is none.
fn divide(rules: &RuleSet, r: &Request, outputs: &[(String, usize)]) -> Result<Split, String> {
    let given = |name: &str, n: usize| match name.strip_prefix("was ") {
        Some(name) => r.base.is_some() && source(name, n).is_some(),
        None => source(name, n).is_some() || rules.external.get(name) == Some(&n),
    };
    let parsed = live(with_base(&rules.parsed, r.base.is_some()), &given);
    Ok(split(&parsed, outputs, &source))
}

/// The facts that `local` reads of one revision's files, or hands on as they are.
fn read_by(local: &Local, rules: &RuleSet, base: bool) -> Uses {
    let [now, was] = reads(&local.rules, &rules.external);
    let mut uses = if base { was } else { now };
    for (name, n) in &local.exports {
        let name = name.strip_prefix("was ").unwrap_or(name);
        if source(name, *n).is_some() {
            uses.insert(name.into(), [vec![None; *n]].into());
        }
    }
    uses
}

fn want(uses: &Uses) -> Want {
    Want::from_predicates(uses.keys().map(String::as_str))
}

impl Cache {
    /// Where a check of `root` with these rules keeps things, if that can be told.
    pub fn find(root: &Path, rules: &Path) -> Option<Cache> {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
        let home = || var("XDG_CACHE_HOME").or_else(|| Some(var("HOME")?.join(".cache")));
        let dir = var("GRASP_CACHE_DIR").or_else(|| Some(home()?.join("grasp")))?;
        let root = std::fs::canonicalize(root).ok()?;
        let rules = std::fs::canonicalize(rules).ok()?;
        let name = name_hash(&format!("{}\0{}", root.display(), rules.display()));
        Some(Cache {
            dir,
            name: format!("{name:016x}"),
            build: env!("GRASP_BUILD").into(),
        })
    }

    /// Forget what was saved.
    pub fn clear(&self, rules: &RuleSet) {
        for side in SIDES {
            let _ = std::fs::remove_file(self.place(rules, side).path);
        }
    }

    /// The state of one side of a check. Its key covers all that its content follows from
    /// besides the source files themselves.
    fn place(&self, rules: &RuleSet, side: &str) -> Place {
        let mut h = Sha256::new();
        for part in [&*self.build, side, &*rules.text]
            .into_iter()
            .chain(rules.exclude.iter().map(String::as_str))
        {
            h.update((part.len() as u64).to_le_bytes());
            h.update(part);
        }
        Place {
            path: self.dir.join(format!("{}-{side}.state", self.name)),
            key: h.finalize().into(),
        }
    }
}

/// Check a working tree, against a base revision if one is given.
pub fn check(rules: &RuleSet, r: &Request) -> Result<Outcome, String> {
    let once = |rules: &RuleSet, r: &Request| once(rules, r).map_err(|e| rules.told(e));
    let Some(cache) = &r.cache else {
        return once(rules, r);
    };
    once(rules, r).or_else(|_| {
        // A full disk or a damaged state must not stop a check, nor slow down every later one.
        cache.clear(rules);
        once(rules, &Request { cache: None, ..*r })
    })
}

/// Rows of constants, as they are written in a rule but without quotes.
pub type Table = Vec<Vec<String>>;

/// What `rules` derive for each of `preds`.
pub fn ask(rules: &RuleSet, r: &Request, preds: &[(&str, usize)]) -> Result<Vec<Table>, String> {
    let outputs: Vec<(String, usize)> = preds.iter().map(|(p, n)| (p.to_string(), *n)).collect();
    let run = evaluate(rules, r, &outputs).map_err(|e| rules.told(e))?;
    let tables = preds
        .iter()
        .map(|(p, n)| table(&run.engine, p, *n))
        .collect();
    Ok(tables)
}

fn table(e: &Engine, pred: &str, n: usize) -> Table {
    e.rows(pred, n)
        .into_iter()
        .map(|row| row.iter().map(|&id| show(&e.terms, id)).collect())
        .collect()
}

/// The rules evaluated, and what that took.
struct Run {
    engine: Engine,
    done: Done,
    /// Files parsed for the base revision.
    was_parsed: usize,
    rules_t: f64,
    external: ExternalData,
}

fn once(rules: &RuleSet, r: &Request) -> Result<Outcome, String> {
    let run = evaluate(rules, r, &outputs(r.examples))?;
    let t = Instant::now();
    let mut out = read(&run.engine, run.done.broken, r.examples);
    if r.head.is_none() {
        out.quote(&Texts {
            root: r.root,
            files: &Files::new(),
            disk: true,
            base: None,
            revs: r.base.into_iter().collect(),
        });
    }
    let ExternalData {
        facts,
        provided,
        warnings,
    } = run.external;
    out.n_facts = run.done.facts + facts.len();
    out.n_parsed = run.done.parsed + run.was_parsed;
    out.missing_externals = rules
        .external_used
        .iter()
        .filter(|p| !provided.contains(p))
        .cloned()
        .collect();
    out.external_warnings = warnings;
    out.about_change = about_change(&rules.parsed);
    out.timings = vec![
        ("parse", run.done.parse),
        ("facts", run.done.link),
        ("rules", run.rules_t),
        ("read", t.elapsed().as_secs_f64()),
    ];
    Ok(out)
}

fn evaluate(rules: &RuleSet, r: &Request, outputs: &[(String, usize)]) -> Result<Run, String> {
    // Listing the files takes as long as preparing the rules.
    std::thread::scope(|s| {
        let tree = s.spawn(|| match r.head {
            Some(rev) => Tree::git(r.root, rev, &rules.exclude),
            None => Ok(Tree::disk(r.root, &rules.exclude)),
        });
        evaluate_tree(rules, r, outputs, || {
            let listed = tree.join();
            listed.unwrap_or_else(|_| Err("listing the files failed".into()))
        })
    })
}

fn evaluate_tree(
    rules: &RuleSet,
    r: &Request,
    outputs: &[(String, usize)],
    tree: impl FnOnce() -> Result<Tree, String>,
) -> Result<Run, String> {
    let parts = divide(rules, r, outputs)?;
    let mut engine = Engine::from_rules(parts.global)?;
    let place = |side: &str| r.cache.as_ref().map(|c| c.place(rules, side));
    let (mut was_rows, mut was_parsed) = (None, 0);
    if let Some(rev) = r.base {
        let uses = read_by(&parts.base, rules, true);
        let side = Side {
            local: &parts.base,
            tests: &tests(&uses),
            args: ArgReads::of(&parts.base, true, &rules.external),
            want: want(&uses),
            base: true,
            place: place(SIDES[0]),
        };
        let tree = Tree::git(r.root, rev, &rules.exclude)?;
        let (rows, done) = pipeline::run(&side, tree)?;
        (was_rows, was_parsed) = (Some(rows), done.parsed);
    }
    let external = match r.facts.is_empty() && r.scip.is_empty() {
        true => ExternalData::default(),
        false => load_external(r.root, r.facts, r.scip, &rules.external)?,
    };
    let mut buf = vec![];
    for f in &external.facts {
        engine.stage(f, true, &mut buf)?;
    }
    let uses = read_by(&parts.now, rules, false);
    let side = Side {
        local: &parts.now,
        tests: &tests(&uses),
        args: ArgReads::of(&parts.now, false, &rules.external),
        want: want(&uses),
        base: false,
        place: place(side(r.examples, r.base.is_some())),
    };
    let (rows, done) = pipeline::run(&side, tree()?)?;
    let t = Instant::now();
    fn input<'a>(local: &'a Local, units: &'a dyn Units) -> Input<'a> {
        Input {
            exports: &local.exports,
            units,
        }
    }
    let mut inputs = vec![input(&parts.now, &rows)];
    inputs.extend(was_rows.as_ref().map(|u| input(&parts.base, u)));
    engine.evaluate(&inputs, outputs, SMALL)?;
    Ok(Run {
        engine,
        done,
        was_parsed,
        rules_t: t.elapsed().as_secs_f64(),
        external,
    })
}
