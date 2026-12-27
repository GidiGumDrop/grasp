//! What `grasp check` prints for people and agents: findings by rule, then the verdict.

use crate::check::{Finding, Outcome};
use crate::cli::Failure;
use crate::options::Args;
use crate::outcome::whereabouts;
use crate::report::{Verdict, blocking, errors};
use crate::style::{Style, count};
use grasp_link::clean_str;
use std::io::Write;
use std::path::Path;

/// Findings shown per rule unless all are asked for: enough to see what is wrong.
const SHOWN: usize = 10;
/// Where code starts, if the places before it are short enough.
const COLUMN: usize = 60;
const LONGEST: usize = 80;

struct Page<'a> {
    out: &'a mut dyn Write,
    style: Style,
    all: bool,
    /// Whether something was left out that `-v` shows.
    more: bool,
    res: &'a Outcome,
}

/// Findings by rule, in the order of the rules' first findings.
fn by_rule<'a>(found: &[&'a Finding]) -> Vec<Vec<&'a Finding>> {
    let mut out: Vec<Vec<&Finding>> = vec![];
    for f in found {
        match out.iter_mut().find(|g| g[0].rule == f.rule) {
            Some(g) => g.push(f),
            None => out.push(vec![f]),
        }
    }
    out
}

/// A line of code, no longer than fits, and nothing in it that a terminal would obey.
pub fn cut(line: &str) -> String {
    let line = line.trim().replace('\t', " ");
    let line = clean_str(&line);
    match line.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}...", line[..end].trim_end()),
        None => line.to_string(),
    }
}

/// A path as it is written from here.
pub fn short(path: &Path) -> String {
    let here = std::env::current_dir().unwrap_or_default();
    let path = path.strip_prefix(&here).unwrap_or(path);
    path.strip_prefix(".").unwrap_or(path).display().to_string()
}

/// What a finding is about, as people would write it: rules can name it by a tuple, which its
/// identity in a baseline spells out.
pub fn readable(subject: &str) -> String {
    let mut rest = subject;
    match term(&mut rest) {
        Some(said) if rest.is_empty() && subject.starts_with('(') => said,
        _ => subject.to_string(),
    }
}

/// Reads one term off the start: `('f', a, b)` is `f(a, b)`, and with no name `a, b`.
fn term(rest: &mut &str) -> Option<String> {
    let quote = rest.chars().next()?;
    if quote == '\'' || quote == '"' {
        let (mut out, mut chars) = (String::new(), rest.char_indices().skip(1));
        while let Some((i, c)) = chars.next() {
            match c {
                '\\' => out.push(chars.next()?.1),
                c if c == quote => {
                    *rest = &rest[i + 1..];
                    return Some(out);
                }
                c => out.push(c),
            }
        }
        return None;
    }
    let Some(inside) = rest.strip_prefix('(') else {
        let end = rest.find([',', ')'])?;
        let (out, after) = rest.split_at(end);
        *rest = after;
        return Some(out.to_string());
    };
    *rest = inside;
    let mut parts = vec![];
    while !rest.starts_with(')') {
        parts.push(term(rest)?);
        *rest = rest.trim_start_matches(',').trim_start();
    }
    *rest = &rest[1..];
    let args = parts.split_off(1.min(parts.len()));
    match parts.first()?.as_str() {
        "" => Some(args.join(", ")),
        "at" => Some(args.first()?.clone() + ":" + args.get(1)?),
        name => Some(format!("{name}({})", args.join(", "))),
    }
}

impl Page<'_> {
    /// One rule's findings, under one heading.
    fn group(
        &mut self,
        label: &str,
        found: &[&Finding],
        note: Option<&str>,
    ) -> Result<(), Failure> {
        let (s, m) = (self.style, self.res.meta(&found[0].rule));
        let rule = format!("[{}]", found[0].rule);
        writeln!(self.out, "{label}{}: {}", s.bold(&rule), s.bold(&m.title))?;
        let shown = if self.all { found.len() } else { SHOWN };
        let places: Vec<String> = found
            .iter()
            .take(shown)
            .map(|f| whereabouts(&f.path, f.line))
            .collect();
        let widths = places.iter().map(String::len).filter(|&n| n <= COLUMN);
        let width = widths.max().unwrap_or(0);
        for (f, place) in found.iter().zip(&places) {
            let gap = " ".repeat(width.saturating_sub(place.len()) + 2);
            let code = match f.snippet.trim() {
                "" => readable(&f.subject),
                code => code.to_string(),
            };
            writeln!(self.out, "  {}{gap}{}", s.place(place), cut(&code))?;
            if self.all && !f.snippet.trim().is_empty() {
                writeln!(self.out, "      {}", s.dim(&readable(&f.subject)))?;
            }
        }
        if found.len() > shown {
            self.more = true;
            let more = format!("and {} more", found.len() - shown);
            writeln!(self.out, "  {}", s.dim(&more))?;
        }
        if self.all {
            writeln!(self.out, "  {} {}", s.dim("why:"), m.why)?;
        }
        match note {
            Some(n) => writeln!(self.out, "  {}\n", s.dim(n))?,
            None => writeln!(self.out, "  {} {}\n", s.dim("fix:"), m.fix)?,
        }
        Ok(())
    }

    fn errors(&mut self, by_rule: &[Vec<&Finding>]) -> Result<(), Failure> {
        let label = self.style.severity("error");
        by_rule.iter().try_for_each(|g| self.group(&label, g, None))
    }

    fn line(&mut self, label: &str, text: &str) -> Result<(), Failure> {
        writeln!(self.out, "{label}: {text}")?;
        Ok(())
    }

    /// What kept grasp from checking everything.
    fn problems(&mut self, v: &Verdict) -> Result<(), Failure> {
        let s = self.style;
        for w in &v.warnings {
            self.line(&s.caution("warning"), w)?;
        }
        for r in &v.vacuous {
            let label = format!("{}{}", s.bad("error"), s.bold(&format!("[{r}]")));
            self.line(
                &label,
                "matches nothing in this codebase, so it checks nothing",
            )?;
        }
        for e in &self.res.parse_errors {
            self.line(&s.bad("error"), &format!("cannot parse {e}"))?;
        }
        for p in &v.missing_externals {
            let text = format!("no current facts for `{p}`, pass them with --facts FILE");
            self.line(&s.unsure("undecided"), &text)?;
        }
        let any = [
            v.warnings.len(),
            v.vacuous.len(),
            self.res.parse_errors.len(),
            v.missing_externals.len(),
        ];
        if any.iter().any(|&n| n > 0) {
            writeln!(self.out)?;
        }
        Ok(())
    }

    fn verdict(&mut self, v: &Verdict, undecided: usize) -> Result<(), Failure> {
        let (s, res) = (self.style, self.res);
        let n_errors = errors(res, &v.new).len();
        let n_warnings = v.new.len() - n_errors;
        let head = match v.code {
            0 => s.good("Passed"),
            3 => s.unsure("Undecided"),
            _ => s.bad("Failed"),
        };
        let mut said = vec![];
        match (n_errors, n_warnings) {
            (0, 0) => {}
            (n, 0) => said.push(count(n, "new error")),
            (0, n) => said.push(count(n, "new warning")),
            (e, w) => {
                let (e, w) = (count(e, "error"), count(w, "warning"));
                said.push(format!(
                    "{} ({e}, {w})",
                    count(n_errors + n_warnings, "new finding")
                ));
            }
        }
        if v.code == 2 {
            said.push("not everything could be checked".into());
        }
        if undecided > 0 {
            self.more |= v.code != 3;
            said.push(count(undecided, "undecided place"));
        }
        if said.is_empty() {
            said.push("nothing new".into());
        }
        writeln!(self.out, "{head}: {}", said.join(", "))?;

        let seconds: f64 = res.timings.iter().map(|t| t.1).sum();
        let ran = res.meta.len() - v.differential.len();
        let mut rest = vec![format!("{} in {seconds:.2}s", count(ran, "rule"))];
        if v.accepted > 0 {
            rest.push(format!(
                "{} in the baseline",
                count(v.accepted, "known finding")
            ));
        }
        if v.fixed > 0 {
            let gone = count(v.fixed as usize, "baseline entry");
            rest.push(format!("{gone} no longer needed"));
        }
        if !v.differential.is_empty() {
            let need = count(v.differential.len(), "more rule");
            rest.push(format!("{need} with --base REV"));
        }
        if self.more && !self.all {
            rest.push("-v shows the rest".into());
        }
        writeln!(self.out, "{}", s.dim(&rest.join(", ")))?;
        if self.all {
            let t: Vec<String> = res
                .timings
                .iter()
                .map(|(k, t)| format!("{k} {t:.2}s"))
                .collect();
            let facts = count(res.n_facts, "fact");
            let facts = format!("{} parsed, {facts}", count(res.n_parsed, "file"));
            writeln!(self.out, "{}", s.dim(&format!("{facts}, {}", t.join(", "))))?;
            if !v.differential.is_empty() {
                let names = v.differential.join(", ");
                writeln!(
                    self.out,
                    "{}",
                    s.dim(&format!("not run without --base: {names}"))
                )?;
            }
        }
        Ok(())
    }
}

/// Warnings, then errors, then the verdict: what matters most is where reading starts, at the
/// end. An agent that is handed all of it reads from the top.
pub fn write_text(
    out: &mut dyn Write,
    a: &Args,
    res: &Outcome,
    v: &Verdict,
    block_all: bool,
) -> Result<(), Failure> {
    let style = Style::of(a);
    let mut page = Page {
        out,
        style,
        all: a.verbose,
        more: false,
        res,
    };
    let errors = by_rule(&errors(res, &v.new));
    if a.errors_first {
        page.errors(&errors)?;
        page.problems(v)?;
    }
    let unknowns = match a.verbose {
        true => res.unknowns.iter().collect(),
        false => blocking(res, block_all),
    };
    for g in by_rule(&unknowns) {
        let note = "grasp cannot tell whether these break the rule";
        page.group(&style.unsure("undecided"), &g, Some(note))?;
    }
    if !a.errors_only {
        let is_error = |f: &&Finding| res.meta(&f.rule).severity != "error";
        let warnings: Vec<&Finding> = v.new.iter().filter(is_error).collect();
        for g in by_rule(&warnings) {
            page.group(&style.severity(&res.meta(&g[0].rule).severity), &g, None)?;
        }
    }
    if !a.errors_first {
        page.errors(&errors)?;
        page.problems(v)?;
    }
    page.verdict(v, res.unknowns.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_obeys_nothing_in_a_line_of_code() {
        assert_eq!(cut("\tx =\t1 \x1b[2J\u{202e}"), "x = 1 <U+001B>[2J<U+202E>");
        assert_eq!(cut(&"\u{e9}".repeat(81)), "\u{e9}".repeat(80) + "...");
    }

    #[test]
    fn subjects_read_naturally() {
        assert_eq!(readable("a.b.f"), "a.b.f");
        assert_eq!(readable("('', 'a.b', 3)"), "a.b, 3");
        assert_eq!(
            readable("('field', 'C', ('', 'x', \"it's\"))"),
            "field(C, x, it's)"
        );
        assert_eq!(readable("('at', 'a.py', 4, 1)"), "a.py:4");
        assert_eq!(readable("('', 'a'"), "('', 'a'");
        assert_eq!(readable("(anything) else"), "(anything) else");
    }
}
