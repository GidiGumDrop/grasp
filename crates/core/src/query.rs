//! `grasp query`: ask the facts of a codebase what a rule's body would match, without writing
//! the rule. What the rules in `.grasp/` conclude can be asked for as well.

use crate::check::{Outcome, Session};
use crate::cli::{Failure, find_rules};
use crate::json::Json;
use crate::logic::{Values, made_of, narrowed, ordered, text, visible};
use crate::options::Args;
use crate::reads::literals;
use crate::rules::{self, RuleSet};
use crate::serve;
use crate::show;
use crate::style::{Style, count};
use crate::text::cut;
use grasp_engine::Engine;
use grasp_engine::read::parse;
use grasp_engine::store::{Id, Term};
use grasp_engine::syntax::{Ast, Atom, Lit, Rule};
use std::io::{BufRead, Write};

/// What the question is called as a rule.
const ANSWER: &str = "grasp_query";
/// Answers shown unless `--limit` says otherwise.
const SHOWN: usize = 50;
/// Alternatives of a question that are looked into when none matches.
const TRIED: usize = 3;
/// How wide a column gets before the next one moves.
const COLUMN: usize = 48;

const HOW: &str = "\
Ask with the body of a rule, such as  call(At, F, _, \"eval\"), def(F, function, M, _)
  p(X) :- ...   keeps p for the questions that follow
  facts NAME    says what a fact means
  quit          ends this
";

/// A question, once it is known to be one.
struct Question {
    /// The rules' text, and this question as one of them.
    rules: RuleSet,
    variables: Vec<String>,
}

/// Where the statements a question can build on come from.
struct Asking<'a> {
    a: &'a Args,
    /// What was defined while asking.
    kept: String,
}

/// The one body that `question` is.
fn body(question: &str) -> Result<Vec<Lit>, String> {
    let parsed = parse(&format!("{ANSWER} :- {question}\n."))?;
    if parsed.iter().any(|r| r.head.name != ANSWER) {
        return Err("ask one thing at a time: the body of one rule, without its head".into());
    }
    let first = parsed.into_iter().next();
    Ok(first.map(|r| r.body).unwrap_or_default())
}

/// Whether `line` concludes something, not only asks. In a text, `:-` says nothing.
fn is_statement(line: &str) -> bool {
    line.contains(":-") && body(line.trim_end_matches('.')).is_err()
}

impl Asking<'_> {
    /// The rules, with `more` as another file of them.
    fn load(&self, more: &str) -> Result<RuleSet, Failure> {
        let dir = self.a.rules.clone().or_else(|| find_rules(&self.a.root));
        let more = vec![
            ("kept".to_string(), self.kept.clone()),
            ("query".to_string(), more.to_string()),
        ];
        rules::load_with(dir.as_deref(), more).map_err(|e| {
            let own = |line: &str| line.starts_with("query:") || line.starts_with("kept:");
            match e.lines().any(own) {
                true => Failure::Other(format!("this cannot be asked\n{e}")),
                false => Failure::Rules(e),
            }
        })
    }

    fn question(&self, asked: &str) -> Result<Question, Failure> {
        let asked = asked.trim().trim_end_matches('.');
        let body = body(asked).map_err(|e| Failure::Other(format!("this cannot be asked: {e}")))?;
        let mut variables = visible(&body);
        variables.retain(|v| !v.starts_with('_'));
        let head = match variables.is_empty() {
            true => ANSWER.to_string(),
            false => format!("{ANSWER}({})", variables.join(",")),
        };
        let rules = self.load(&format!("{head} :- {asked}\n."))?;
        let earlier = |r: &Rule| literals(&r.body).iter().any(|(p, _)| p.starts_with("was "));
        if self.a.base.is_none()
            && rules
                .parsed
                .iter()
                .any(|r| r.head.name == ANSWER && earlier(r))
        {
            let e = "was(..) is about an earlier revision: say which with --base REV";
            return Err(Failure::Usage(e.into()));
        }
        Ok(Question { rules, variables })
    }

    /// Keep a statement for the questions that follow, if it is valid.
    fn keep(&mut self, statement: &str) -> Result<(), Failure> {
        self.load(statement)?;
        self.kept.push_str(statement);
        self.kept.push('\n');
        Ok(())
    }

    /// The code with only the statements that `seeds` need, evaluated.
    fn evaluate(&self, rules: &RuleSet, seeds: Vec<Rule>) -> Result<Evaluated, Failure> {
        let mut all = seeds.clone();
        let needed = made_of(&rules.parsed, seeds.iter().collect());
        all.extend(needed.into_iter().skip(seeds.len()).cloned());
        evaluate(self.a, narrowed(rules, all))
    }
}

pub(crate) struct Evaluated {
    pub session: Session,
    pub res: Outcome,
    /// What the answer is without.
    pub gaps: Vec<String>,
}

/// Evaluate `rules` over the code at the root, given what else the options name.
pub(crate) fn evaluate(a: &Args, rules: RuleSet) -> Result<Evaluated, Failure> {
    if !a.root.is_dir() {
        let e = format!("there is no directory {}", a.root.display());
        return Err(Failure::Usage(e));
    }
    let mut session = Session::new(rules, &a.root, a.base.as_deref()).map_err(Failure::Other)?;
    session
        .set_external(&a.facts, &a.scip)
        .map_err(Failure::Other)?;
    let res = session.check(false).map_err(Failure::Other)?;
    let broken = res.parse_errors.iter();
    let mut gaps: Vec<String> = broken.map(|e| format!("could not read {e}")).collect();
    let missing = res.missing_externals.iter();
    gaps.extend(missing.map(|p| format!("nothing gives {p}: pass --facts FILE")));
    Ok(Evaluated { session, res, gaps })
}

pub(crate) fn rendered(e: &Engine, id: Id) -> String {
    let mut out = String::new();
    e.terms.show(id, &mut out);
    out
}

/// The path of a place, and its line.
pub(crate) fn place(e: &Engine, id: Id) -> Option<(&str, u32)> {
    match e.terms.get(id) {
        Term::At(p, line, _) => match e.terms.get(p) {
            Term::Str(path) => Some((path, line)),
            _ => None,
        },
        _ => None,
    }
}

/// What a relation holds, in order, as far as it is about the file that `--path` names.
fn held<'e>(a: &Args, e: &'e Engine, name: &str, arity: usize) -> Vec<&'e [Id]> {
    let mut rows = e.rows(name, arity);
    if let Some(path) = &a.path {
        let here = |id: &Id| place(e, *id).is_some_and(|(p, _)| p == path);
        rows.retain(|row| row.iter().any(here));
    }
    rows.sort_by(|x, y| {
        let each = x.iter().zip(*y).map(|(x, y)| e.terms.cmp(*x, *y));
        each.into_iter()
            .find(|o| o.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    rows
}

/// The variables of `body` as the arguments of a head.
fn head(name: String, variables: Vec<String>) -> Atom {
    let args = variables.into_iter().map(Ast::Var).collect();
    Atom { name, args }
}

/// How many ways there are to match `body` up to each of its parts, in the order they are tried.
pub(crate) fn how_far(
    a: &Args,
    rules: &RuleSet,
    body: &[Lit],
) -> Result<Vec<(String, usize)>, Failure> {
    let body = ordered(body);
    let upto = |n: usize| Rule {
        head: head(format!("step {n}"), visible(&body[..n])),
        body: body[..n].to_vec(),
        line: 1,
    };
    let seeds: Vec<Rule> = (1..=body.len()).map(upto).collect();
    let arities: Vec<usize> = seeds.iter().map(|r| r.head.args.len()).collect();
    let kept = String::new();
    let done = Asking { a, kept }.evaluate(rules, seeds)?;
    let engine = done.session.engine();
    let found = arities.iter().enumerate();
    let found = found.map(|(i, n)| engine.rows(&format!("step {}", i + 1), *n).len());
    let parts = body.iter().map(|l| text(l, &Values::new()));
    Ok(parts.zip(found).collect())
}

/// Show where a body that matches nothing stops matching.
pub(crate) fn write_steps(
    out: &mut dyn Write,
    s: Style,
    steps: &[(String, usize)],
) -> Result<(), Failure> {
    let width = steps.iter().map(|(part, _)| part.len()).max().unwrap_or(0);
    let last = steps.iter().position(|(_, n)| *n == 0);
    for (i, (part, n)) in steps.iter().enumerate() {
        let part = format!("{part:<width$}");
        match last {
            Some(last) if i > last => writeln!(out, "  {}", s.dim(part.trim_end()))?,
            Some(last) if i == last => writeln!(out, "  {part}  {}", s.bad("nothing"))?,
            _ => writeln!(out, "  {part}  {}", count(*n, "match"))?,
        }
    }
    Ok(())
}

impl Asking<'_> {
    fn answer(&self, asked: &str, out: &mut dyn Write) -> Result<(), Failure> {
        let q = self.question(asked)?;
        let is_asked = |r: &&Rule| r.head.name == ANSWER;
        let seeds: Vec<Rule> = q.rules.parsed.iter().filter(is_asked).cloned().collect();
        let done = self.evaluate(&q.rules, seeds.clone())?;
        let engine = done.session.engine();
        let rows = held(self.a, engine, ANSWER, q.variables.len());
        if self.a.json {
            return self.write_json(&q, engine, &rows, &done.gaps, out);
        }
        let s = Style::of(self.a);
        self.write_rows(&q, engine, &rows, out)?;
        for gap in &done.gaps {
            writeln!(out, "{} {gap}", s.caution("Incomplete:"))?;
        }
        if rows.is_empty() && self.a.path.is_none() {
            for r in seeds.iter().take(TRIED) {
                // This only helps: a body that cannot be taken apart has been answered already.
                if let Ok(steps) = how_far(self.a, &q.rules, &r.body) {
                    write_steps(out, s, &steps)?;
                }
            }
        }
        Ok(())
    }

    fn write_rows(
        &self,
        q: &Question,
        e: &Engine,
        rows: &[&[Id]],
        out: &mut dyn Write,
    ) -> Result<(), Failure> {
        let s = Style::of(self.a);
        if rows.is_empty() {
            writeln!(out, "{}", s.caution("Nothing matches"))?;
            return Ok(());
        }
        if q.variables.is_empty() {
            writeln!(out, "{}", s.good("Yes"))?;
            return Ok(());
        }
        let shown = &rows[..rows.len().min(self.a.limit.unwrap_or(SHOWN))];
        let cell = |id: &Id| match place(e, *id) {
            Some((path, line)) => format!("{path}:{line}"),
            None => cut(&rendered(e, *id)),
        };
        let cells: Vec<Vec<String>> = shown.iter().map(|r| r.iter().map(cell).collect()).collect();
        let width = |i: usize| {
            let column = cells.iter().map(|r| r[i].chars().count());
            let widest = column.chain([q.variables[i].len()]).max().unwrap_or(0);
            widest.min(COLUMN)
        };
        let widths: Vec<usize> = (0..q.variables.len()).map(width).collect();
        let line = |cells: &[String]| {
            let padded = cells.iter().zip(&widths).map(|(c, w)| format!("{c:<w$}"));
            padded.collect::<Vec<_>>().join("  ").trim_end().to_string()
        };
        writeln!(out, "{}", s.bold(&line(&q.variables)))?;
        for row in &cells {
            writeln!(out, "{}", line(row))?;
        }
        let all = count(rows.len(), "answer");
        let more = match rows.len() - shown.len() {
            0 => String::new(),
            _ => format!(", {} shown: see more with --limit N", shown.len()),
        };
        writeln!(out, "{}", s.dim(&format!("{all}{more}")))?;
        Ok(())
    }

    fn write_json(
        &self,
        q: &Question,
        e: &Engine,
        rows: &[&[Id]],
        gaps: &[String],
        out: &mut dyn Write,
    ) -> Result<(), Failure> {
        let strings = |xs: &[String]| Json::Arr(xs.iter().map(Json::from).collect());
        let answer = |row: &&[Id]| {
            let cells = q.variables.iter().zip(*row);
            Json::Obj(
                cells
                    .map(|(v, id)| (v.clone(), Json::Str(rendered(e, *id))))
                    .collect(),
            )
        };
        let shown = rows.iter().take(self.a.limit.unwrap_or(usize::MAX));
        let all = Json::obj([
            ("variables", strings(&q.variables)),
            ("count", Json::Int(rows.len() as i64)),
            ("answers", Json::Arr(shown.map(answer).collect())),
            ("incomplete", strings(gaps)),
        ]);
        writeln!(out, "{}", all.dump())?;
        Ok(())
    }

    /// Answer one line of a conversation.
    fn line(&mut self, line: &str, out: &mut dyn Write) -> Result<(), Failure> {
        match line.split_once(' ').unwrap_or((line, "")) {
            ("" | "%", _) => Ok(()),
            ("help" | "?", _) => Ok(write!(out, "{HOW}")?),
            ("facts", names) => {
                let names = names.split_whitespace().map(str::to_string).collect();
                let about = Args {
                    names,
                    path: None,
                    ..self.a.clone()
                };
                show::facts(&about, out).map(drop)
            }
            _ if is_statement(line) => self.keep(line),
            _ => self.answer(line, out),
        }
    }
}

/// `grasp query QUESTION`.
pub fn run(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let [question] = a.names.as_slice() else {
        let e = "quote one question, such as grasp query 'call(At, F, _, \"eval\")'";
        return Err(Failure::Usage(e.into()));
    };
    let kept = String::new();
    Asking { a, kept }.answer(question, out)?;
    Ok(0)
}

/// `grasp query` alone: a question a line. A person at a terminal may get one wrong and go on;
/// a script may not.
pub fn converse(
    a: &Args,
    input: &mut dyn BufRead,
    terminal: bool,
    out: &mut dyn Write,
) -> Result<i32, Failure> {
    if !a.names.is_empty() {
        return run(a, out);
    }
    if !a.root.is_dir() {
        let what = a.root.display();
        let e = format!("there is no directory {what}, and a question has parentheses");
        return Err(Failure::Usage(e));
    }
    let (s, kept) = (Style::of(a), String::new());
    let mut asking = Asking { a, kept };
    if terminal {
        write!(out, "{HOW}")?;
    }
    loop {
        if terminal {
            write!(out, "{} ", s.bold("?"))?;
            out.flush()?;
        }
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 || matches!(line.trim(), "quit" | "exit") {
            return Ok(0);
        }
        match asking.line(line.trim(), out) {
            Err(Failure::Closed) => return Err(Failure::Closed),
            Err(f) if terminal => drop(serve::report(f, s, out)),
            done => done?,
        }
    }
}
