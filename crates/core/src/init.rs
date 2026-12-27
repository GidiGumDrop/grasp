//! `grasp init`: rules for a codebase that exists. Installs the packs that fit it, writes down
//! the conventions it already follows, accepts what breaks a rule today, and shows what the
//! rules would have caught in its history.

use crate::baseline;
use crate::check::{Finding, Outcome};
use crate::cli::{Failure, RULES_DIR, load};
use crate::history::{self, History, Span};
use crate::learn;
use crate::once::{self, Cache, Request};
use crate::options::Args;
use crate::outcome::whereabouts;
use crate::packs::{self, Pack};
use crate::style::{Style, count, language, listed};
use crate::survey::{Survey, survey};
use crate::text::{cut, short};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A rule that only warns and finds this much does not fit the codebase.
const TOO_MANY: usize = 200;
/// Commits that `init` looks back on, and for how long at most.
const COMMITS: usize = 60;
const LOOK_BACK: Duration = Duration::from_secs(8);
/// Examples shown of anything.
const SHOWN: usize = 5;

const SETTINGS: &str = "\
% What grasp leaves out here. Paths are globs, in which * also matches /.
%   exclude(\"legacy/*\").        do not look at these files
%   off(\"file-size\").           do not check this rule
%   base_branch(\"dev\").         work is merged into dev, not into the default branch
";

/// Output that may close, as that of `grasp init | head` does: the rules are made all the same.
struct Heard<'a>(&'a mut dyn Write);

fn unless_closed<T>(done: std::io::Result<T>, else_: T) -> std::io::Result<T> {
    match done {
        Err(e) if e.kind() == ErrorKind::BrokenPipe => Ok(else_),
        done => done,
    }
}

impl Write for Heard<'_> {
    fn write(&mut self, text: &[u8]) -> std::io::Result<usize> {
        unless_closed(self.0.write(text), text.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        unless_closed(self.0.flush(), ())
    }
}

struct Setup<'a> {
    a: &'a Args,
    dir: PathBuf,
    out: &'a mut dyn Write,
    style: Style,
}

/// Try the same packs and learner as init, even in a repo with custom rules.
/// The guard owns all generated files and cleans up on errors too.
pub fn scan(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    if a.rules.is_some() {
        return Err(Failure::Usage(
            "scan tries fresh rules. Use check --rules DIR to run existing ones.".into(),
        ));
    }
    let scratch = tempfile::Builder::new().prefix(".grasp-scan-").tempdir()?;
    let mut trial = a.clone();
    trial.rules = Some(scratch.path().into());
    trial.no_baseline = true;
    run(&trial, out)
}

pub fn run(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let style = Style::of(a);
    if a.list_packs {
        return list_packs(out, style);
    }
    let packs: Vec<&Pack> = a.packs.iter().map(|n| known(n)).collect::<Result<_, _>>()?;
    let mut out = Heard(out);
    let mut setup = Setup {
        dir: a.rules.clone().unwrap_or_else(|| a.root.join(RULES_DIR)),
        a,
        out: &mut out,
        style,
    };
    let there = std::fs::read_dir(&setup.dir).is_ok_and(|mut d| d.next().is_some());
    match (there, packs.is_empty()) {
        (true, false) => setup.add(&packs),
        (true, true) => Err(Failure::Other(format!(
            "{} is there already. Add a pack with grasp init --pack NAME, or see grasp rules.",
            short(&setup.dir)
        ))),
        _ => {
            let entries = std::fs::read_dir(&setup.dir);
            let new = !setup.dir.exists() || entries.is_ok_and(|mut d| d.next().is_none());
            let done = setup.start(&packs);
            if done.is_err() && new {
                // Half of the rules would keep the next grasp init from making them.
                let _ = std::fs::remove_dir_all(&setup.dir);
            }
            done
        }
    }
}

fn known(name: &str) -> Result<&'static Pack, Failure> {
    packs::find(name).ok_or_else(|| {
        let names: Vec<&str> = packs::PACKS.iter().map(|p| p.name).collect();
        Failure::Usage(format!(
            "there is no pack `{name}`, only {}",
            names.join(", ")
        ))
    })
}

fn list_packs(out: &mut dyn Write, s: Style) -> Result<i32, Failure> {
    for p in packs::PACKS {
        let langs: Vec<String> = p.langs.iter().map(|l| language(l).to_string()).collect();
        let only = match langs.as_slice() {
            [] => String::new(),
            langs => format!("  ({} only)", listed(langs)),
        };
        let name = s.place(&format!("{:<10}", p.name));
        writeln!(out, "{name}{}{}", p.summary, s.dim(&only))?;
    }
    writeln!(out, "\nAdd one with grasp init --pack NAME")?;
    Ok(0)
}

/// The ids of the rules a pack has.
fn rules_of(p: &Pack) -> usize {
    p.files()
        .map(|(_, text)| text.matches("\nrule(\"").count())
        .sum()
}

impl Setup<'_> {
    fn title(&mut self, text: &str) -> Result<(), Failure> {
        writeln!(self.out, "\n{}", self.style.bold(text))?;
        Ok(())
    }

    /// A line of a list: a name, and what there is to say about it.
    fn row(&mut self, name: &str, text: &str) -> Result<(), Failure> {
        let name = self.style.place(&format!("{name:<14}"));
        writeln!(self.out, "  {name}{text}")?;
        self.out.flush()?;
        Ok(())
    }

    fn put(&self, path: &str, text: &str) -> Result<(), Failure> {
        packs::put(&self.dir, path, text).map_err(Failure::Other)
    }

    /// Add packs to rules that are there.
    fn add(&mut self, packs: &[&Pack]) -> Result<i32, Failure> {
        for p in packs {
            let kept = packs::install(&self.dir, p).map_err(Failure::Other)?;
            let rules = count(rules_of(p), "rule");
            writeln!(self.out, "{} {}: {rules}", self.style.good("Added"), p.name)?;
            for path in kept {
                let file = short(&self.dir.join(path));
                let says = "is there already, and differs from the pack's: it is left as it is";
                writeln!(self.out, "  {} {says}", self.style.caution(&file))?;
            }
        }
        let next = "Run grasp check to see what they find, and grasp baseline to accept it.";
        writeln!(self.out, "{next}")?;
        Ok(0)
    }

    /// Rules for a codebase that has none.
    fn start(&mut self, asked: &[&Pack]) -> Result<i32, Failure> {
        let t = Instant::now();
        let needs: Vec<&str> = packs::PACKS.iter().filter_map(|p| p.needs).collect();
        let found = survey(&self.a.root, &needs);
        if found.langs.is_empty() {
            return Err(Failure::Other(
                "there is no Python, TypeScript, JavaScript, Rust, Go or Bash here".into(),
            ));
        }
        self.settings(&found)?;
        self.packs(&found, asked)?;
        self.learn(&found)?;
        let now = self.accept()?;
        if self.a.commits != Some(0) {
            self.look_back()?;
        }
        if self.a.cmd == "scan" {
            let rules = count(now.meta.len(), "rule");
            writeln!(
                self.out,
                "\nPreviewed {rules}. Run grasp init to install them in .grasp/."
            )?;
            return Ok(0);
        }
        self.next(&found, &now, t.elapsed().as_secs_f64())?;
        Ok(0)
    }

    fn settings(&mut self, found: &Survey) -> Result<(), Failure> {
        let langs: Vec<String> = found
            .written_in()
            .into_iter()
            .map(|(l, n)| format!("{} of {l}", count(n, "file")))
            .collect();
        writeln!(self.out, "{} {}", self.style.good("Read"), listed(&langs))?;
        let mut text = String::from(SETTINGS);
        for g in &found.exclude {
            text.push_str(&format!("\nexclude({}).", grasp_link::q(g)));
        }
        if !found.exclude.is_empty() {
            text.push('\n');
            let left_out = format!("Left out, not written here: {}", found.exclude.join(" "));
            writeln!(self.out, "{}", self.style.dim(&left_out))?;
        }
        self.put("settings.lp", &text)
    }

    fn packs(&mut self, found: &Survey, asked: &[&Pack]) -> Result<(), Failure> {
        let langs: Vec<&str> = found.langs.iter().map(|(l, _)| *l).collect();
        let fits = |p: &&Pack| {
            let used = p.needs.is_none_or(|n| found.uses.contains(n));
            p.default && used && p.is_for(&langs) || asked.iter().any(|q| q.name == p.name)
        };
        self.title("Rules that hold anywhere")?;
        for p in packs::PACKS.iter().filter(fits) {
            packs::install(&self.dir, p).map_err(Failure::Other)?;
            self.row(p.name, p.summary)?;
        }
        Ok(())
    }

    fn learn(&mut self, found: &Survey) -> Result<(), Failure> {
        let learned = learn::learn(&self.a.root, &found.exclude).map_err(Failure::Other)?;
        if learned.is_empty() {
            return Ok(());
        }
        let written = learn::write(&learned);
        self.put("learned.lp", &written.rules)?;
        for (path, text) in &written.examples {
            self.put(&format!("fixtures/{path}"), text)?;
        }
        self.title("Learned from this code, which already does it")?;
        for s in written.summary {
            self.row(s.rule, &s.says)?;
        }
        Ok(())
    }

    fn check(&self) -> Result<Outcome, Failure> {
        let request = Request {
            root: &self.a.root,
            head: None,
            base: None,
            facts: &[],
            scip: &[],
            examples: false,
            cache: if self.a.cmd == "scan" || self.a.no_cache {
                None
            } else {
                Cache::find(&self.a.root, &self.dir)
            },
        };
        once::check(&load(&self.dir)?, &request).map_err(Failure::Other)
    }

    /// Turn off what does not fit, and accept the rest of what is found, so that from now on
    /// only what is new counts.
    fn accept(&mut self) -> Result<Outcome, Failure> {
        let mut now = self.check()?;
        let mut by_rule: BTreeMap<String, usize> = BTreeMap::new();
        for f in &now.violations {
            *by_rule.entry(f.rule.clone()).or_default() += 1;
        }
        by_rule.retain(|rule, n| *n > TOO_MANY && now.meta(rule).severity == "warn");
        // Rules about change have nothing to look at without a base revision.
        let idle = now
            .vacuous()
            .into_iter()
            .filter(|r| !now.about_change.contains(r));
        let idle: Vec<String> = idle.collect();
        if !by_rule.is_empty() || !idle.is_empty() {
            let path = self.dir.join("settings.lp");
            let mut text = std::fs::read_to_string(&path)?;
            for (rule, n) in &by_rule {
                let why = format!("  % finds {} here", count(*n, "place"));
                text.push_str(&format!("\noff({}).{why}\n", grasp_link::q(rule)));
            }
            for rule in &idle {
                let off = grasp_link::q(rule);
                text.push_str(&format!(
                    "\noff({off}).  % there is nothing for it to check\n"
                ));
            }
            std::fs::write(&path, text)?;
            now = self.check()?;
        }
        self.title("Found today")?;
        if !now.parse_errors.is_empty() {
            for message in &now.parse_errors {
                writeln!(self.out, "  Could not parse {message}")?;
            }
        } else if now.violations.is_empty() {
            writeln!(self.out, "  Nothing: every rule holds")?;
        }
        self.worst(&now)?;
        for (rule, n) in &by_rule {
            let off = format!(
                "{rule} is off: {} is more than a rule that fits would",
                count(*n, "finding")
            );
            writeln!(self.out, "  {}", self.style.dim(&off))?;
        }
        let found = !now.violations.is_empty() || !now.unknowns.is_empty();
        if found && !self.a.no_baseline {
            let text = baseline::to_baseline(&now.violations, &now.unknowns);
            std::fs::write(self.dir.join("baseline.lp"), text)?;
        }
        Ok(now)
    }

    /// What is found by rule, errors first, with one place each.
    fn worst(&mut self, now: &Outcome) -> Result<(), Failure> {
        let mut rules: Vec<(&str, Vec<&Finding>)> = vec![];
        for f in &now.violations {
            match rules.iter_mut().find(|(rule, _)| *rule == f.rule) {
                Some((_, all)) => all.push(f),
                None => rules.push((&f.rule, vec![f])),
            }
        }
        rules.sort_by_key(|(rule, all)| (now.meta(rule).severity != "error", all.len()));
        let width = rules.iter().map(|(rule, _)| rule.len()).max().unwrap_or(0);
        let s = self.style;
        for (rule, all) in rules {
            let severity = &now.meta(rule).severity;
            let gap = " ".repeat(if severity == "error" { 4 } else { 2 });
            let place = whereabouts(&all[0].path, all[0].line);
            let n = format!("{:>4}", all.len());
            writeln!(
                self.out,
                "  {}{gap}{rule:<width$}{n}  {}",
                s.severity(severity),
                s.place(&place)
            )?;
        }
        Ok(())
    }

    fn look_back(&mut self) -> Result<(), Failure> {
        self.title("What these rules would have flagged")?;
        self.out.flush()?;
        let (rules, t) = (load(&self.dir)?, Instant::now());
        let span = Span {
            root: &self.a.root,
            rules_dir: &self.dir,
            commits: self.a.commits.unwrap_or(COMMITS),
            temporary: self.a.cmd == "scan",
            cached: !self.a.no_cache,
            time: Some(LOOK_BACK),
        };
        // Not every codebase is in git, and a history can be too odd to go through.
        match history::replay(&rules, &span, &mut |_, _| ()) {
            Ok(seen) if seen.looked > 0 => {
                write_history(self.out, self.style, &seen, SHOWN)?;
                if t.elapsed() > LOOK_BACK {
                    let more = "  There was no time for more here: grasp history goes further back";
                    writeln!(self.out, "{}", self.style.dim(more))?;
                }
                Ok(())
            }
            _ => Ok(writeln!(self.out, "  No history here to look at")?),
        }
    }

    fn next(&mut self, found: &Survey, now: &Outcome, seconds: f64) -> Result<(), Failure> {
        let s = self.style;
        let rules = count(now.meta.len(), "rule");
        let dir = short(&self.dir);
        let ready = s.good("Ready");
        writeln!(
            self.out,
            "\n{ready}: {rules} in {dir}, made in {seconds:.1}s"
        )?;
        if !now.violations.is_empty() && !self.a.no_baseline {
            let known = count(now.violations.len(), "finding");
            writeln!(
                self.out,
                "{known} accepted in baseline.lp: only new ones fail from now on."
            )?;
        }
        if !found.linters.is_empty() {
            let linters = found.linters.join(" and ");
            writeln!(
                self.out,
                "Keep {linters}: grasp checks what a linter does not."
            )?;
        }
        self.title("Next")?;
        for (command, what) in [
            ("grasp check", "check the code"),
            ("grasp rules", "see every rule and what it finds"),
            ("grasp connect", "have your coding agent, git and CI run it"),
        ] {
            writeln!(self.out, "  {}{what}", s.place(&format!("{command:<16}")))?;
        }
        let docs = ["AGENTS.md", "CLAUDE.md", "CONTRIBUTING.md"];
        let docs = docs.iter().filter(|d| self.a.root.join(d).is_file());
        if let Some(doc) = docs.map(|d| d.to_string()).next() {
            let ask = format!(
                "Run grasp facts. Then turn every rule in {doc} that can be checked into a rule in \
                 {dir}, each with a good and a bad example, until grasp test passes."
            );
            writeln!(
                self.out,
                "\nTo have the rules in {doc} enforced too, tell your agent:"
            )?;
            writeln!(self.out, "  {}", s.dim(&ask))?;
        }
        Ok(())
    }
}

/// The commits that broke rules, the newest first, `shown` of them.
pub fn write_history(
    out: &mut dyn Write,
    s: Style,
    seen: &History,
    shown: usize,
) -> Result<(), Failure> {
    let of = format!("the last {}", count(seen.looked, "commit"));
    if seen.caught.is_empty() {
        writeln!(out, "  Nothing: {of} broke no rule")?;
        return Ok(());
    }
    writeln!(out, "  {} of {of}", s.bold(&seen.caught.len().to_string()))?;
    for c in seen.caught.iter().take(shown) {
        let (commit, title) = (s.place(&c.commit.short), cut(&c.commit.title));
        writeln!(out, "  {commit} {title} {}", s.dim(&c.commit.when))?;
        for f in c.found.iter().take(2) {
            let place = s.place(&whereabouts(&f.path, f.line));
            writeln!(
                out,
                "    {} {place}  {}",
                s.bad(&f.rule),
                s.dim(&cut(&f.snippet))
            )?;
        }
        if c.found.len() > 2 {
            let more = format!("and {} more", c.found.len() - 2);
            writeln!(out, "    {}", s.dim(&more))?;
        }
    }
    if seen.caught.len() > shown {
        let more = seen.caught.len() - shown;
        writeln!(
            out,
            "  {}",
            s.dim(&format!("and {more} more: grasp history"))
        )?;
    }
    Ok(())
}

/// `grasp history`.
pub fn history(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let dir = crate::cli::rules_dir(a)?;
    let rules = load(&dir)?;
    let span = Span {
        root: Path::new(&a.root),
        rules_dir: &dir,
        commits: a.commits.unwrap_or(COMMITS),
        time: None,
        temporary: false,
        cached: !a.no_cache,
    };
    let seen = history::replay(&rules, &span, &mut |_, _| ()).map_err(Failure::Other)?;
    writeln!(
        out,
        "{}",
        Style::of(a).bold("What today's rules would have flagged")
    )?;
    write_history(out, Style::of(a), &seen, usize::MAX)?;
    Ok(0)
}
