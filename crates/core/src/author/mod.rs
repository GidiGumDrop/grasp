//! `grasp rule new`: a rule from a template, with an example of code that keeps it and one that
//! breaks it. Nothing is written before the rule agrees with both and has something to look at
//! in the codebase, so what is written passes `grasp test` and `grasp check` can use it.

mod ask;
mod draft;
mod example;
mod render;

pub use draft::Draft;

use crate::check::{Finding, Outcome, Session};
use crate::cli::{Failure, load, rules_dir};
use crate::learn::example::Example;
use crate::options::Args;
use crate::packs::put;
use crate::program::{is_manifest, language};
use crate::query::evaluate;
use crate::rules::{self, RuleSet};
use crate::source::{self, Files};
use crate::style::{Style, count};
use crate::text::{cut, readable, short};
use ask::Wizard;
use grasp_engine::read::parse;
use grasp_engine::syntax::Atom;
use std::collections::BTreeSet;
use std::io::{BufRead, Write};
use std::path::Path;

/// Findings shown of a new rule.
const SHOWN: usize = 5;

/// A rule ready to be written.
struct New {
    text: String,
    examples: Vec<Example>,
    findings: Vec<Finding>,
    /// Names in it that nothing in the codebase has, each as what is not there.
    unseen: Vec<String>,
}

fn other(e: impl Into<String>) -> Failure {
    Failure::Other(e.into())
}

/// Refuse what would clash with the rules there are.
fn unclaimed(d: &Draft, dir: &Path, rules: &RuleSet, text: &str) -> Result<(), Failure> {
    let id = d.one("--id");
    let own = parse(text).map_err(Failure::Other)?;
    if rules
        .parsed
        .iter()
        .filter_map(rules::rule_id)
        .any(|r| r == id)
        || rules.off.contains(id)
    {
        return Err(other(format!(
            "there is a rule {id} already: choose another name with --id"
        )));
    }
    for path in [format!("{id}.lp"), format!("fixtures/{id}")] {
        let path = dir.join(path);
        if path.exists() {
            let path = short(&path);
            return Err(other(format!(
                "{path} is there already: choose another name with --id"
            )));
        }
    }
    let prefix = format!("{}_", d.prefix());
    let same = |x: &Atom, y: &Atom| x.name == y.name && x.args.len() == y.args.len();
    let taken = own.iter().map(|r| &r.head).find(|head| {
        let mut there = rules.parsed.iter();
        head.name.starts_with(&prefix) && there.any(|r| same(&r.head, head))
    });
    match taken {
        Some(head) => Err(other(format!(
            "the rules define {} already: choose another name with --id",
            head.name
        ))),
        None => Ok(()),
    }
}

/// What the rule makes of one example, together with the files that all examples share.
fn flags(rules: &RuleSet, id: &str, common: &Files, example: &[Example]) -> Result<bool, Failure> {
    let mut files = common.clone();
    let mut own = BTreeSet::new();
    for (path, text) in example {
        // `RULE/CASE/` comes first.
        let path = path.splitn(3, '/').last().unwrap_or(path);
        own.insert(path);
        files.insert(path.to_string(), text.clone().into_bytes());
    }
    let mut s = Session::with_files(rules.clone(), Path::new("."), None).map_err(Failure::Other)?;
    let res = s.check_files(files, false).map_err(Failure::Other)?;
    if !res.parse_errors.is_empty() {
        return Err(other(res.parse_errors.join("\n")));
    }
    let found = |f: &Finding| f.rule == id && own.contains(f.path.as_str());
    Ok(res.violations.iter().any(found))
}

/// The first pair of examples that the rule agrees with.
fn prove(a: &Args, d: &Draft, dir: &Path, rules: &RuleSet) -> Result<Vec<Example>, Failure> {
    let shared = dir.join("fixtures/_common");
    let common = match shared.is_dir() {
        true => source::from_dir(&shared, &[]),
        false => Files::new(),
    };
    let local = |module: &str| {
        let is = |end: &str| a.root.join(format!("{module}{end}")).is_file();
        [
            ".ts",
            ".tsx",
            ".js",
            ".jsx",
            "/index.ts",
            "/index.tsx",
            "/index.js",
        ]
        .into_iter()
        .any(is)
    };
    for [good, bad] in example::pairs(d, &local) {
        // One that cannot be parsed is no example, whatever the rule makes of it.
        let agrees = matches!(flags(rules, d.one("--id"), &common, &good), Ok(false))
            && matches!(flags(rules, d.one("--id"), &common, &bad), Ok(true));
        if agrees {
            return Ok([good, bad].concat());
        }
    }
    Err(other(
        "no example could be made that breaks this rule, so nothing was written. Look at the \
         names in it: grasp facts --path FILE shows what grasp calls things in a file that has \
         them, and grasp query tries out what a rule of your own would match.",
    ))
}

/// Make the rule that `d` describes, and try it on its examples and on the codebase.
fn make(a: &Args, d: &Draft, dir: &Path) -> Result<New, Failure> {
    let there = load(dir)?;
    let text = render::rule(d);
    unclaimed(d, dir, &there, &text)?;
    let file = format!("{}.lp", d.one("--id"));
    let with = rules::load_with(Some(dir), vec![(file.clone(), text.clone())]);
    let with = with.map_err(Failure::Rules)?;
    let examples = prove(a, d, dir, &with)?;
    // The other rules have nothing to do with what this one finds.
    let alone = vec![(file, text.clone()), ("seen".into(), render::seen(d))];
    let alone = RuleSet {
        exclude: there.exclude,
        ..rules::load_with(None, alone).map_err(Failure::Rules)?
    };
    let here = Args {
        path: None,
        ..a.clone()
    };
    let done = evaluate(&here, alone)?;
    if let Some(gap) = done.gaps.first() {
        return Err(other(gap.as_str()));
    }
    let seen = done.session.engine().rows("grasp_seen", 1);
    let terms = &done.session.engine().terms;
    let seen: BTreeSet<String> = seen
        .iter()
        .map(|r| crate::outcome::show(terms, r[0]))
        .collect();
    let target = match d.one("--template") {
        "restricted-call" => "call of",
        "restricted-import" => "import of",
        _ => "decorator",
    };
    let mut unseen = vec![];
    for (flag, what) in [
        ("--target", target),
        ("--within", "module"),
        ("--allow", "module"),
    ] {
        let names = d.all(flag).iter().filter(|n| !seen.contains(*n));
        unseen.extend(names.map(|n| format!("{what} {n}")));
    }
    usable(&done.res, &unseen)?;
    Ok(New {
        text,
        examples,
        findings: done.res.violations,
        unseen,
    })
}

/// `grasp check` fails on a rule that looks at nothing.
fn usable(res: &Outcome, unseen: &[String]) -> Result<(), Failure> {
    if res.vacuous().is_empty() {
        return Ok(());
    }
    let hint = match unseen {
        [] => String::new(),
        names => format!(" There is no {}.", names.join(" or ")),
    };
    Err(other(format!(
        "nothing in this codebase is what the rule is about, so nothing was written.{hint}"
    )))
}

impl New {
    /// Write everything, or nothing.
    fn write(&self, dir: &Path, id: &str) -> Result<(), Failure> {
        let rule = format!("{id}.lp");
        let mut all = self.examples.iter();
        let written = all
            .try_for_each(|(path, text)| put(dir, &format!("fixtures/{path}"), text))
            .and_then(|()| put(dir, &rule, &self.text));
        written.map_err(|e| {
            // Neither was there before.
            let _ = std::fs::remove_dir_all(dir.join("fixtures").join(id));
            let _ = std::fs::remove_file(dir.join(&rule));
            other(e)
        })
    }

    /// The rule and its examples as text.
    fn preview(&self) -> String {
        let mut out = self.text.clone();
        for (path, text) in &self.examples {
            out.push_str(&format!("\n--- fixtures/{path}\n{text}"));
        }
        out
    }

    fn report(&self, out: &mut dyn Write, s: Style) -> Result<(), Failure> {
        for name in &self.unseen {
            let note = format!("there is no {name} in this codebase yet: check the name");
            writeln!(out, "{} {note}", s.caution("Note:"))?;
        }
        let n = count(self.findings.len(), "place");
        writeln!(out, "It finds {n} in this codebase today")?;
        for f in self.findings.iter().take(SHOWN) {
            let place = s.place(&format!("{}:{}", f.path, f.line));
            let code = match f.snippet.is_empty() {
                true => readable(&f.subject),
                false => cut(&f.snippet),
            };
            writeln!(out, "  {place}  {code}")?;
        }
        if self.findings.len() > SHOWN {
            let more = format!("and {} more", self.findings.len() - SHOWN);
            writeln!(out, "  {}", s.dim(&more))?;
        }
        Ok(())
    }
}

/// `grasp rule new`. With `input` there is someone to ask for what the options do not say.
pub fn run(a: &Args, input: Option<&mut dyn BufRead>, out: &mut dyn Write) -> Result<i32, Failure> {
    if a.names != ["new"] {
        return Err(Failure::Usage("write a rule with grasp rule new".into()));
    }
    let (s, dir) = (Style::of(a), rules_dir(a)?);
    let exclude = load(&dir)?.exclude;
    let stamps = source::stamps(&a.root, &exclude);
    let sources = stamps.keys().filter(|p| !is_manifest(p));
    let langs: BTreeSet<&str> = sources.map(|p| language(p)).collect();
    let langs: Vec<&str> = langs.into_iter().collect();
    if langs.is_empty() {
        let root = a.root.display();
        return Err(other(format!("{root} has no code that grasp reads")));
    }
    let mut d = a.draft.clone();
    let new = match input {
        None => {
            d.settle(&langs).map_err(Failure::Usage)?;
            make(a, &d, &dir)?
        }
        Some(input) => {
            let mut wizard = Wizard {
                input,
                out: &mut *out,
                style: s,
            };
            wizard.fill(&mut d, &langs)?;
            d.settle(&langs).map_err(Failure::Usage)?;
            let new = make(a, &d, &dir)?;
            if !d.dry_run && !wizard.agree(&new.preview())? {
                writeln!(out, "Nothing was written")?;
                return Ok(0);
            }
            new
        }
    };
    let id = d.one("--id");
    if d.dry_run {
        writeln!(out, "{}", new.preview())?;
    } else {
        new.write(&dir, id)?;
        let rule = short(&dir.join(format!("{id}.lp")));
        let examples = short(&dir.join("fixtures").join(id));
        let done = s.good("Wrote");
        writeln!(
            out,
            "{done} {rule}, with a good and a bad example in {examples}/"
        )?;
    }
    new.report(out, s)?;
    if !d.dry_run {
        let next = match new.findings.is_empty() {
            true => "grasp check now holds it.",
            false => "Fix these, or accept them with grasp baseline.",
        };
        writeln!(out, "{next}")?;
    }
    Ok(0)
}
