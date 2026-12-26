//! `grasp explain RULE --trace`: for each finding, the facts it follows from and the statements
//! that led from one to the other. Evaluation keeps no record of this, so every statement the
//! rule is made of is evaluated once more with all of its variables kept.

use crate::cli::{Failure, load, rules_dir};
use crate::logic::{Values, atom, made_of, narrowed, text, visible};
use crate::options::Args;
use crate::outcome::{Finding, Texts, show, whereabouts};
use crate::query::{evaluate, how_far, place, rendered, write_steps};
use crate::rules::RuleSet;
use crate::show::unknown_rule;
use crate::source::Files;
use crate::style::{Style, count};
use crate::text::{cut, readable};
use grasp_engine::Engine;
use grasp_engine::store::{Id, Term};
use grasp_engine::syntax::{Ast, Atom, Cmp, Lit, Rule};
use rustc_hash::{FxHashMap, FxHashSet};
use std::io::Write;

/// Findings traced unless `--limit` says otherwise.
const SHOWN: usize = 3;
/// Conclusions followed from a finding down to facts.
const DEEPEST: usize = 1000;

/// A statement of the rules, and the same with everything it matched as its head.
struct Traced {
    rule: Rule,
    /// Its body's conclusions and facts: those with arguments that the head repeats.
    atoms: Vec<Atom>,
    /// What the rest of its body can be written with.
    values: Vec<String>,
    /// What each aggregate came to, by the name its value has.
    results: Vec<String>,
}

/// Something true: a predicate and its arguments.
type Fact<'e> = (&'e str, &'e [Id]);
/// One way a statement concluded something: which statement, and all it matched.
type Way<'e> = (usize, &'e [Id]);

/// Give what is not a variable or constant a name, so that the head can repeat it.
fn named(t: &Ast, fresh: &mut usize) -> Ast {
    match t {
        Ast::Any => {
            *fresh += 1;
            Ast::Var(format!("Any_{fresh}"))
        }
        Ast::Fun(f, xs) => Ast::Fun(f.clone(), xs.iter().map(|x| named(x, fresh)).collect()),
        _ => t.clone(),
    }
}

impl Traced {
    fn new(rule: &Rule) -> Traced {
        let (mut fresh, mut rule) = (0, rule.clone());
        let (mut atoms, mut results) = (vec![], vec![]);
        for l in &mut rule.body {
            match l {
                Lit::Atom { neg: false, atom } => {
                    atom.args = atom.args.iter().map(|t| named(t, &mut fresh)).collect();
                    atoms.push(atom.clone());
                }
                Lit::Agg { guards, .. } => {
                    let name = format!("Result_{}", results.len());
                    guards.push((Cmp::Eq, Ast::Var(name.clone())));
                    results.push(name);
                }
                _ => {}
            }
        }
        let values = visible(&rule.body);
        Traced {
            rule,
            atoms,
            values,
            results,
        }
    }

    /// The statement to evaluate: what it concludes, all that it matched, its variables.
    fn statement(&self, i: usize) -> Rule {
        let mut args = self.rule.head.args.clone();
        args.extend(self.atoms.iter().flat_map(|a| a.args.iter().cloned()));
        args.extend(self.values.iter().cloned().map(Ast::Var));
        Rule {
            head: Atom {
                name: format!("trace {i}"),
                args,
            },
            ..self.rule.clone()
        }
    }

    fn arity(&self) -> usize {
        let atoms: usize = self.atoms.iter().map(|a| a.args.len()).sum();
        self.rule.head.args.len() + atoms + self.values.len()
    }

    /// What the positive parts of the body were, in one way it matched.
    fn matched<'s>(&'s self, row: &'s [Id]) -> impl Iterator<Item = Fact<'s>> {
        let mut at = self.rule.head.args.len();
        self.atoms.iter().map(move |a| {
            let from = at;
            at += a.args.len();
            (&*a.name, &row[from..at])
        })
    }
}

/// All ways to conclude anything the rule is made of.
struct Ways<'e> {
    engine: &'e Engine,
    rules: &'e RuleSet,
    traced: &'e [Traced],
    of: FxHashMap<Fact<'e>, Vec<Way<'e>>>,
    derived: FxHashSet<(&'e str, usize)>,
    /// A way for what was found to follow from facts, and in how many steps at most.
    good: FxHashMap<Fact<'e>, (usize, Way<'e>)>,
    /// What does not follow in this many steps.
    bad: FxHashMap<Fact<'e>, usize>,
}

impl<'e> Ways<'e> {
    fn new(engine: &'e Engine, rules: &'e RuleSet, traced: &'e [Traced]) -> Ways<'e> {
        let mut of: FxHashMap<Fact, Vec<Way>> = FxHashMap::default();
        let mut derived = FxHashSet::default();
        for (i, t) in traced.iter().enumerate() {
            let (name, n) = (&*t.rule.head.name, t.rule.head.args.len());
            derived.insert((name, n));
            for row in engine.rows(&format!("trace {i}"), t.arity()) {
                of.entry((name, &row[..n])).or_default().push((i, row));
            }
        }
        Ways {
            engine,
            rules,
            traced,
            of,
            derived,
            good: FxHashMap::default(),
            bad: FxHashMap::default(),
        }
    }

    /// Whether `fact` follows from facts in at most this many steps. What it follows from does
    /// in fewer, so nothing is ever explained by itself.
    fn follows(&mut self, fact: Fact<'e>, steps: usize) -> bool {
        if !self.derived.contains(&(fact.0, fact.1.len())) {
            return true;
        }
        if self.good.get(&fact).is_some_and(|(n, _)| *n <= steps) {
            return true;
        }
        if steps == 0 || self.bad.get(&fact).is_some_and(|n| *n >= steps) {
            return false;
        }
        let traced = self.traced;
        for way in self.of.get(&fact).cloned().unwrap_or_default() {
            let mut from = traced[way.0].matched(way.1);
            if from.all(|f| self.follows(f, steps - 1)) {
                self.good.insert(fact, (steps, way));
                return true;
            }
        }
        self.bad.insert(fact, steps);
        false
    }

    fn written(&self, fact: Fact) -> String {
        let args: Vec<String> = fact.1.iter().map(|id| rendered(self.engine, *id)).collect();
        atom(fact.0, &args)
    }

    /// Write how `fact` came about below `depth`, each conclusion in full only once.
    fn write(
        &self,
        fact: Fact<'e>,
        depth: usize,
        seen: &mut FxHashSet<Fact<'e>>,
        page: &mut Page,
    ) -> Result<(), Failure> {
        let text = self.written(fact);
        let Some((_, (i, row))) = self.good.get(&fact) else {
            let from = match self.derived.contains(&(fact.0, fact.1.len())) {
                true => "it takes too many steps to tell",
                false if self.rules.external.contains_key(fact.0) => "given",
                false => "in the code",
            };
            return page.line(depth, &text, from);
        };
        let t = &self.traced[*i];
        let place = self.rules.place(t.rule.line);
        if !seen.insert(fact) && !t.rule.body.is_empty() {
            return page.line(depth, &text, "as above");
        }
        page.line(depth, &text, &place)?;
        let known = &row[row.len() - t.values.len()..];
        let known = t.values.iter().cloned().zip(known);
        let known: Values = known
            .map(|(v, id)| (v, rendered(self.engine, *id)))
            .collect();
        let (mut matched, mut results) = (t.matched(row), t.results.iter());
        for l in &t.rule.body {
            match l {
                Lit::Atom { neg: false, .. } => {
                    if let Some(from) = matched.next() {
                        self.write(from, depth + 1, seen, page)?;
                    }
                }
                Lit::Atom { .. } => {
                    page.line(depth + 1, &self::text(l, &known), "there is none")?
                }
                Lit::Cmp(..) => page.line(depth + 1, &self::text(l, &known), "holds")?,
                Lit::Agg { fun, elems, guards } => {
                    let result = results.next().and_then(|r| known.get(r));
                    let says = format!("it is {}", result.map_or("", String::as_str));
                    let own = Lit::Agg {
                        fun: *fun,
                        elems: elems.clone(),
                        guards: guards[..guards.len() - 1].to_vec(),
                    };
                    page.line(depth + 1, &self::text(&own, &known), &says)?;
                }
            }
        }
        Ok(())
    }
}

struct Page<'a> {
    out: &'a mut dyn Write,
    style: Style,
}

impl Page<'_> {
    fn line(&mut self, depth: usize, text: &str, from: &str) -> Result<(), Failure> {
        let from = self.style.dim(&format!("[{from}]"));
        writeln!(self.out, "  {}{text}  {from}", "  ".repeat(depth))?;
        Ok(())
    }
}

/// Whether `r` is how rule `id` finds something.
fn finds(r: &Rule, id: &str) -> bool {
    matches!(&*r.head.name, "violation" | "unknown")
        && matches!(r.head.args.first(), Some(Ast::Str(x)) if x == id)
}

/// The findings of rule `id`, by place, in the file that `--path` names.
fn findings<'e>(a: &Args, id: &str, ways: &Ways<'e>) -> Vec<(String, u32, Fact<'e>)> {
    let e = ways.engine;
    let mut out = vec![];
    for name in ["violation", "unknown"] {
        for row in e.rows(name, 3) {
            if e.terms.get(row[0]) != Term::Str(id) {
                continue;
            }
            // `was(At)` is a place in the base revision.
            let at = match e.terms.get(row[2]) {
                Term::Fun("was", [at]) => *at,
                _ => row[2],
            };
            let (path, line) = place(e, at).unwrap_or_default();
            out.push((path.to_string(), line, (name, row)));
        }
    }
    if let Some(path) = &a.path {
        out.retain(|(p, ..)| p == path);
    }
    out.sort_by_cached_key(|(p, line, f)| (p.clone(), *line, ways.written(*f)));
    out
}

/// Say how far each statement that could find something gets.
fn nothing(a: &Args, rules: &RuleSet, id: &str, out: &mut dyn Write) -> Result<(), Failure> {
    let s = Style::of(a);
    writeln!(out, "{}", s.bold("It finds nothing"))?;
    for r in rules.parsed.iter().filter(|r| finds(r, id)) {
        writeln!(out, "\n{}", s.place(&rules.place(r.line)))?;
        write_steps(out, s, &how_far(a, rules, &r.body)?)?;
    }
    Ok(())
}

pub fn run(a: &Args, id: &str, out: &mut dyn Write) -> Result<i32, Failure> {
    let rules = load(&rules_dir(a)?)?;
    if !rules
        .parsed
        .iter()
        .any(|r| crate::rules::rule_id(r) == Some(id))
    {
        return Err(unknown_rule(&rules, id));
    }
    let own = rules.parsed.iter().filter(|r| finds(r, id)).collect();
    let own = made_of(&rules.parsed, own);
    let traced: Vec<Traced> = own.iter().map(|r| Traced::new(r)).collect();
    let mut all: Vec<Rule> = own.into_iter().cloned().collect();
    all.extend(traced.iter().enumerate().map(|(i, t)| t.statement(i)));
    let done = evaluate(a, narrowed(&rules, all))?;
    let s = Style::of(a);
    for gap in &done.gaps {
        writeln!(out, "{} {gap}", s.caution("Incomplete:"))?;
    }
    let mut ways = Ways::new(done.session.engine(), &rules, &traced);
    let found = findings(a, id, &ways);
    if found.is_empty() {
        let changes = crate::reads::about_change(&rules.parsed).contains(id);
        match a.base.is_none() && changes {
            true => {
                let e = format!("{id} is about change: say since when with --base REV");
                return Err(Failure::Usage(e));
            }
            false if a.path.is_some() => writeln!(out, "It finds nothing in that file")?,
            false => nothing(a, &rules, id, out)?,
        }
        return Ok(0);
    }
    let shown = a.limit.unwrap_or(SHOWN);
    let quoted = quotes(a, &found[..found.len().min(shown)], &ways);
    for ((path, line, fact), quoted) in found.iter().zip(quoted) {
        // The fewest steps there are explain best.
        let _ = (1..=DEEPEST).any(|steps| ways.follows(*fact, steps));
        writeln!(
            out,
            "{}  {quoted}",
            s.place(&whereabouts(path, i64::from(*line)))
        )?;
        let mut page = Page {
            out: &mut *out,
            style: s,
        };
        ways.write(*fact, 0, &mut FxHashSet::default(), &mut page)?;
        writeln!(out)?;
    }
    let all = count(found.len(), "finding");
    let more = match found.len() > shown {
        true => format!(", {shown} shown: see more with --limit N, or one file's with --path FILE"),
        false => String::new(),
    };
    writeln!(out, "{}", s.dim(&format!("{all}{more}")))?;
    Ok(0)
}

/// The lines of code that findings are about, or what they are about where there is none.
fn quotes(a: &Args, found: &[(String, u32, Fact)], ways: &Ways) -> Vec<String> {
    let terms = &ways.engine.terms;
    let finding = |(path, line, fact): &(String, u32, Fact)| Finding {
        rule: String::new(),
        subject: show(terms, fact.1[1]),
        path: path.clone(),
        line: i64::from(*line),
        snippet: String::new(),
        old: matches!(terms.get(fact.1[2]), Term::Fun("was", _)),
    };
    let mut all: Vec<Finding> = found.iter().map(finding).collect();
    let texts = Texts {
        root: &a.root,
        files: &Files::new(),
        disk: true,
        base: None,
        revs: a.base.as_deref().into_iter().collect(),
    };
    texts.quote(all.iter_mut().collect());
    let said = |f: &Finding| match f.snippet.is_empty() {
        true => readable(&f.subject),
        false => cut(&f.snippet),
    };
    all.iter().map(said).collect()
}
