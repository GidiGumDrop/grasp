//! grasp command line. Exit codes: 0 pass, 1 violation, 2 bad rules or usage, 3 blocked on
//! unknown. Output goes to a writer, so a server can run commands for its clients.

use crate::baseline;
use crate::check::{Outcome, Session};
use crate::guard::{self, BaselineMode, Profile};
use crate::report::{self, Verdict};
use crate::rules::{self, RuleSet};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const RULES_DIR: &str = ".grasp";

pub const USAGE: &str =
    "usage: grasp {check,spec,baseline,test,lint,explain,init,lock,scip,osv,mcp,serve} [options] [root]

  check      exit 0 pass, 1 violation, 2 bad rules or usage, 3 blocked on unknown
  spec       what an agent reads instead of a skill file (includes advice)
  baseline   accept today's findings
  test       every rule must flag its bad fixtures and pass its good ones
  lint       check the rules alone
  explain    show how each rule is evaluated, sized on this codebase
  init       bootstrap .grasp/ from detected languages, linters, packs, and prose docs
  lock       write .grasp/rules.sha256 for tamper detection
  scip       convert a .scip index to external JSONL facts
  osv        convert OSV/cargo-audit/pip-audit/npm-audit JSON to external JSONL facts
  mcp        run stdio JSON-RPC 2.0 MCP server (grasp_spec, grasp_check, grasp_test)
  serve      keep sessions in memory and answer `check` and `spec` quickly

options: --rules DIR (default: the nearest .grasp/), --base REV, --baseline FILE, --json,
  --format {text,json,sarif}, -v/--verbose, --errors-only, --path FILE, --no-examples,
  --no-cache, --no-server, --profile {fast,balanced,strict},
  --baseline-mode {warn,error,ignore,ratchet}, --max-memory-mb N, --facts FILE,
  --scip FILE, --verify-rules, --rules-hash HEX, --out FILE, --pack NAME, --list-packs";

/// A command line, parsed.
#[derive(Clone, Debug, Default)]
pub struct Args {
    pub cmd: String,
    pub root: PathBuf,
    pub rules: Option<PathBuf>,
    pub base: Option<String>,
    pub baseline: Option<PathBuf>,
    pub json: bool,
    pub format: Option<String>,
    pub verbose: bool,
    pub errors_only: bool,
    pub path: Option<String>,
    pub no_examples: bool,
    pub no_server: bool,
    pub profile: Option<Profile>,
    pub baseline_mode: Option<BaselineMode>,
    pub max_memory_mb: Option<usize>,
    pub facts: Vec<PathBuf>,
    pub scip: Vec<PathBuf>,
    pub verify_rules: bool,
    pub rules_hash: Option<String>,
    pub out_path: Option<PathBuf>,
    pub packs: Vec<String>,
    pub list_packs: bool,
}

pub enum Failure {
    Usage(String),
    Rules(String),
    Other(String),
}

impl From<std::io::Error> for Failure {
    fn from(e: std::io::Error) -> Self {
        Failure::Other(e.to_string())
    }
}

fn apply_flag<'a>(
    a: &mut Args,
    flag: &str,
    it: &mut impl Iterator<Item = &'a String>,
) -> Result<(), Failure> {
    let mut value = |name: &str| {
        it.next()
            .cloned()
            .ok_or_else(|| Failure::Usage(format!("{name} needs a value")))
    };
    match flag {
        "--rules" => a.rules = Some(value("--rules")?.into()),
        "--base" => a.base = Some(value("--base")?),
        "--baseline" => a.baseline = Some(value("--baseline")?.into()),
        "--path" => a.path = Some(value("--path")?),
        "--facts" => a.facts.push(value("--facts")?.into()),
        "--scip" => a.scip.push(value("--scip")?.into()),
        "--rules-hash" => a.rules_hash = Some(value("--rules-hash")?),
        "--out" => a.out_path = Some(value("--out")?.into()),
        "--pack" => a.packs.push(value("--pack")?),
        "--list-packs" => a.list_packs = true,
        "--format" => set_format(a, &value("--format")?)?,
        "--profile" => {
            a.profile = Some(Profile::parse(&value("--profile")?).map_err(Failure::Usage)?);
        }
        "--baseline-mode" => {
            a.baseline_mode =
                Some(BaselineMode::parse(&value("--baseline-mode")?).map_err(Failure::Usage)?);
        }
        "--max-memory-mb" => {
            let s = value("--max-memory-mb")?;
            a.max_memory_mb = Some(
                s.parse::<usize>()
                    .map_err(|_| Failure::Usage(format!("invalid --max-memory-mb `{s}`")))?,
            );
        }
        "--engine" => {
            let e = value("--engine")?;
            if e != "rust" {
                return Err(Failure::Usage(format!(
                    "--engine {e}: only rust is supported"
                )));
            }
        }
        "--verify-rules" => a.verify_rules = true,
        "--json" => a.json = true,
        "-v" | "--verbose" => a.verbose = true,
        "--errors-only" => a.errors_only = true,
        "--no-examples" => a.no_examples = true,
        "--no-cache" => {}
        "--no-server" => a.no_server = true,
        "-h" | "--help" => return Err(Failure::Usage(String::new())),
        s => return Err(Failure::Usage(format!("unrecognized option {s}"))),
    }
    Ok(())
}

fn set_format(a: &mut Args, fmt: &str) -> Result<(), Failure> {
    if !matches!(fmt, "text" | "json" | "sarif") {
        return Err(Failure::Usage(format!(
            "invalid --format `{fmt}` (expected text, json, or sarif)"
        )));
    }
    if fmt == "json" {
        a.json = true;
    }
    a.format = Some(fmt.into());
    Ok(())
}

pub fn parse(argv: &[String]) -> Result<Args, Failure> {
    let mut it = argv.iter();
    let cmd = it
        .next()
        .ok_or_else(|| Failure::Usage("a command is required".into()))?
        .clone();
    let known = [
        "check", "spec", "baseline", "test", "lint", "explain", "init", "lock", "scip", "osv",
        "mcp", "serve",
    ];
    if !known.contains(&cmd.as_str()) {
        return Err(Failure::Usage(format!("unknown command {cmd:?}")));
    }
    let mut a = Args {
        cmd,
        root: PathBuf::from("."),
        ..Default::default()
    };
    let mut has_root = false;
    while let Some(x) = it.next() {
        if x.starts_with('-') {
            apply_flag(&mut a, x, &mut it)?;
        } else if !has_root {
            a.root = PathBuf::from(x);
            has_root = true;
        } else {
            return Err(Failure::Usage(format!("unexpected argument {x}")));
        }
    }
    Ok(a)
}

pub fn find_rules(start: &Path) -> Option<PathBuf> {
    let start = std::fs::canonicalize(start).ok()?;
    start
        .ancestors()
        .map(|d| d.join(RULES_DIR))
        .find(|d| d.is_dir())
}

pub fn rules_dir(a: &Args) -> Result<PathBuf, Failure> {
    match &a.rules {
        Some(r) => Ok(r.clone()),
        None => find_rules(&a.root).ok_or_else(|| {
            Failure::Usage(format!(
                "no {RULES_DIR}/ directory here or above; pass --rules DIR"
            ))
        }),
    }
}

pub fn load(dir: &Path) -> Result<RuleSet, Failure> {
    rules::load(dir).map_err(Failure::Rules)
}

pub fn run(a: &Args, out: &mut dyn Write, session: Option<&mut Session>) -> Result<i32, Failure> {
    match a.cmd.as_str() {
        "check" => check(a, out, session),
        "spec" => crate::spec::spec(a, out, session),
        "baseline" => write_baseline(a, out),
        "test" => crate::spec::test(a, out),
        "lint" => lint(a, out),
        "explain" => explain(a, out),
        "init" => run_init(a, out),
        "lock" => run_lock(a, out),
        "scip" => run_scip(a, out),
        "osv" => run_osv(a, out),
        _ => Err(Failure::Usage(format!("{} is not run here", a.cmd))),
    }
}

fn lint(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let dir = rules_dir(a)?;
    if a.verify_rules || a.rules_hash.is_some() {
        guard::verify_lock(&dir, a.rules_hash.as_deref()).map_err(Failure::Rules)?;
    }
    let r = load(&dir)?;
    let used: Vec<&str> = r.used.keys().map(String::as_str).collect();
    writeln!(
        out,
        "ok: {} files; facts needed: {}",
        r.files.len(),
        used.join(", ")
    )?;
    Ok(0)
}

fn explain(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let dir = rules_dir(a)?;
    let rules = load(&dir)?;
    let mut s = Session::new(rules, &a.root, None).map_err(Failure::Other)?;
    s.check(false).map_err(Failure::Other)?;
    let text = s.explain();
    let mut rendered = String::new();
    let mut rest = text.as_str();
    while let Some(i) = rest.find("line ") {
        let digits: String = rest[i + 5..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        rendered.push_str(&rest[..i]);
        if digits.is_empty() {
            rendered.push_str("line ");
        } else if let Ok(n) = digits.parse::<usize>() {
            rendered.push_str(&s.rules.place(n));
        } else {
            rendered.push_str("line ");
            rendered.push_str(&digits);
        }
        rest = &rest[i + 5 + digits.len()..];
    }
    rendered.push_str(rest);
    write!(out, "{rendered}")?;
    Ok(0)
}

fn run_init(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    if a.list_packs {
        writeln!(
            out,
            "Available starter packs:\n{}",
            crate::packs::format_list()
        )?;
        return Ok(0);
    }
    let dir = a.rules.clone().unwrap_or_else(|| a.root.join(RULES_DIR));
    let r = crate::init::init(&a.root, &dir, &a.packs).map_err(Failure::Other)?;
    writeln!(
        out,
        "initialized {} (languages: {}; packs: {}; draft advice: {})",
        dir.display(),
        if r.langs.is_empty() {
            "none detected".into()
        } else {
            r.langs.join(", ")
        },
        if r.packs.is_empty() {
            "none".into()
        } else {
            r.packs.join(", ")
        },
        r.advice_count
    )?;
    if !r.linters.is_empty() {
        writeln!(out, "detected linters: {}", r.linters.join(", "))?;
    }
    writeln!(
        out,
        "\nNext prompt for your coding agent:\n{}",
        crate::init::format_prompt(&r)
    )?;
    Ok(0)
}

fn run_lock(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let dir = rules_dir(a)?;
    let (path, digest) = guard::write_lock(&dir).map_err(Failure::Other)?;
    writeln!(out, "wrote {digest} to {}", path.display())?;
    Ok(0)
}

fn run_scip(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let occs = crate::scip::load(&a.root).map_err(Failure::Other)?;
    let jsonl = crate::scip::to_jsonl(&occs, a.base.as_deref());
    write_export(a, out, &jsonl, occs.len(), "occurrences")
}

fn run_osv(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let vulns = crate::osv::load(&a.root).map_err(Failure::Other)?;
    let jsonl = crate::osv::to_jsonl(&vulns, a.base.as_deref());
    write_export(a, out, &jsonl, vulns.len(), "vulnerabilities")
}

fn write_export(
    a: &Args,
    out: &mut dyn Write,
    jsonl: &str,
    count: usize,
    label: &str,
) -> Result<i32, Failure> {
    match &a.out_path {
        Some(p) => {
            std::fs::write(p, jsonl)?;
            writeln!(out, "wrote {count} {label} to {}", p.display())?;
        }
        None => write!(out, "{jsonl}")?,
    }
    Ok(0)
}

pub fn outcome(
    a: &Args,
    session: Option<&mut Session>,
    examples: bool,
) -> Result<(Outcome, PathBuf), Failure> {
    let dir = rules_dir(a)?;
    let profile = a.profile.unwrap_or(Profile::Balanced);
    if a.verify_rules || a.rules_hash.is_some() || profile.verify_lock() {
        guard::verify_lock(&dir, a.rules_hash.as_deref()).map_err(Failure::Rules)?;
    }
    let limit = a.max_memory_mb.or_else(|| profile.default_memory_mb());
    let out = match session {
        Some(s) => {
            if !a.facts.is_empty() || !a.scip.is_empty() {
                s.set_external(&a.facts, &a.scip).map_err(Failure::Other)?;
            }
            let r = s.check(examples).map_err(Failure::Other)?;
            guard::check_memory(limit).map_err(Failure::Other)?;
            r
        }
        None => {
            let rules = load(&dir)?;
            let r = Session::check_once(
                rules,
                &a.root,
                a.base.as_deref(),
                &a.facts,
                &a.scip,
                examples,
            )
            .map_err(Failure::Other)?;
            guard::check_memory(limit).map_err(Failure::Other)?;
            r
        }
    };
    Ok((out, dir))
}

fn needs_base(rules: &Path, rule: &str) -> bool {
    fn lp(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = e.file_name();
            if name == "fixtures" || name == "baseline.lp" {
                continue;
            }
            let Ok(ft) = e.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let p = e.path();
            if ft.is_dir() {
                lp(&p, out);
            } else if p.extension().is_some_and(|x| x == "lp") {
                out.push(p);
            }
        }
    }
    let mut files = vec![];
    lp(rules, &mut files);
    let head = format!("rule(\"{rule}\"");
    files
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .any(|t| t.contains(&head) && t.contains("was("))
}

fn check(a: &Args, out: &mut dyn Write, session: Option<&mut Session>) -> Result<i32, Failure> {
    let profile = a.profile.unwrap_or(Profile::Balanced);
    let mode = a
        .baseline_mode
        .unwrap_or_else(|| profile.default_baseline());
    let (mut res, dir) = outcome(a, session, false)?;
    let v = verdict(a, &mut res, &dir, mode, profile.block_on_unknown())?;
    if a.format.as_deref() == Some("sarif") {
        report::write_sarif(out, &res, &v)?;
    } else if a.json || a.format.as_deref() == Some("json") {
        report::write_json(out, &res, &v)?;
    } else {
        report::write_text(out, a, &res, &v, profile.block_on_unknown())?;
    }
    Ok(v.code)
}

fn verdict(
    a: &Args,
    res: &mut Outcome,
    dir: &Path,
    mode: BaselineMode,
    block_all: bool,
) -> Result<Verdict, Failure> {
    let bpath = a
        .baseline
        .clone()
        .unwrap_or_else(|| dir.join("baseline.lp"));
    let (known, known_unknown) = if mode == BaselineMode::Ignore {
        Default::default()
    } else {
        match std::fs::read_to_string(&bpath) {
            Ok(t) => baseline::read_baseline(&t).map_err(Failure::Rules)?,
            Err(_) => Default::default(),
        }
    };
    let (new, accepted, fixed) = match mode {
        BaselineMode::Error | BaselineMode::Ignore => (res.violations.clone(), 0, 0),
        BaselineMode::Warn | BaselineMode::Ratchet => baseline::ratchet(&res.violations, &known),
    };
    res.unknowns = match mode {
        BaselineMode::Error | BaselineMode::Ignore => res.unknowns.clone(),
        _ => baseline::ratchet(&res.unknowns, &known_unknown).0,
    };
    let (differential, vacuous): (Vec<String>, Vec<String>) = res
        .vacuous()
        .into_iter()
        .partition(|r| a.base.is_none() && needs_base(dir, r));
    let ratchet_failed = mode == BaselineMode::Ratchet && !report::errors(res, &new).is_empty();
    let code = if !vacuous.is_empty() || !res.parse_errors.is_empty() {
        2
    } else if !res.missing_externals.is_empty() {
        3
    } else if !report::errors(res, &new).is_empty() || ratchet_failed {
        1
    } else if !report::blocking(res, block_all).is_empty() {
        3
    } else {
        0
    };
    Ok(Verdict {
        new,
        accepted,
        fixed,
        vacuous,
        differential,
        missing_externals: res.missing_externals.clone(),
        warnings: res.external_warnings.clone(),
        code,
    })
}

fn write_baseline(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let (res, dir) = outcome(a, None, false)?;
    let path = a
        .baseline
        .clone()
        .unwrap_or_else(|| dir.join("baseline.lp"));
    std::fs::write(&path, baseline::to_baseline(&res.violations, &res.unknowns))?;
    writeln!(
        out,
        "wrote {} violations and {} unknowns to {}",
        res.violations.len(),
        res.unknowns.len(),
        path.display()
    )?;
    Ok(0)
}
