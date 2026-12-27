//! The command line, parsed.

use crate::author::Draft;
use crate::cli::Failure;
use crate::connect;
use crate::guard::{BaselineMode, Profile};
use crate::help::{is_command, is_option, takes, unknown_command, unknown_option};
use std::path::PathBuf;

#[derive(Clone, Debug, Default)]
pub struct Args {
    pub cmd: String,
    pub root: PathBuf,
    /// What else was named: where to connect, or which rule or fact to show.
    pub names: Vec<String>,
    pub rules: Option<PathBuf>,
    pub base: Option<String>,
    /// Also accept what `base` breaks. For the hooks: an agent answers for its own work.
    pub accept_base: bool,
    /// The file just edited: rules about change report only what they find there. For the hooks.
    pub edited: Option<String>,
    /// What fails the check comes first, not last as on a terminal. For the hooks.
    pub errors_first: bool,
    pub baseline: Option<PathBuf>,
    pub json: bool,
    pub format: Option<String>,
    pub verbose: bool,
    pub errors_only: bool,
    pub path: Option<String>,
    pub no_examples: bool,
    pub compact: bool,
    pub budget: Option<usize>,
    pub test_rule: Option<String>,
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
    pub no_cache: bool,
    pub no_baseline: bool,
    pub commits: Option<usize>,
    /// How each finding came about, rather than the rule.
    pub trace: bool,
    pub limit: Option<usize>,
    /// What `grasp rule new` is told about the rule to write.
    pub draft: Draft,
    /// What `grasp pack` takes: a Git revision, the directory in it, a list of packs, a checksum
    /// to insist on, and whether edits here may be lost.
    pub rev: Option<String>,
    pub dir: Option<String>,
    pub catalog: Option<PathBuf>,
    pub sha256: Option<String>,
    pub force: bool,
    /// For `learn`: from the commits, and the names of the suggested rules to write.
    pub history: bool,
    pub accept: Vec<String>,
    /// Whether to print colours; None until `main` has looked at where output goes.
    pub color: Option<bool>,
}

fn number(flag: &str, s: &str) -> Result<usize, Failure> {
    s.parse()
        .map_err(|_| Failure::Usage(format!("{flag} takes a number, not `{s}`")))
}

/// Whether `cmd` takes this option.
fn known(cmd: &str, flag: &str) -> Result<(), Failure> {
    let e = match (is_option(flag), takes(cmd, flag)) {
        (_, true) => return Ok(()),
        (true, _) => format!("grasp {cmd} does not take {flag}: see grasp help {cmd}"),
        _ => unknown_option(flag),
    };
    Err(Failure::Usage(e))
}

fn only_rust(engine: &str) -> Result<(), Failure> {
    let e = format!("--engine {engine}: only rust is supported");
    (engine == "rust").then_some(()).ok_or(Failure::Usage(e))
}

fn color(when: &str) -> Result<Option<bool>, Failure> {
    match when {
        "auto" => Ok(None),
        "always" => Ok(Some(true)),
        "never" => Ok(Some(false)),
        s => {
            let e = format!("--color takes auto, always or never, not `{s}`");
            Err(Failure::Usage(e))
        }
    }
}

fn apply_flag<'a>(
    a: &mut Args,
    flag: &str,
    it: &mut impl Iterator<Item = &'a String>,
) -> Result<(), Failure> {
    known(&a.cmd, flag)?;
    let mut value = || match it.next() {
        // `--base --json`: the revision was left out.
        Some(v) if !is_option(v) => Ok(v.clone()),
        _ => Err(Failure::Usage(format!("{flag} needs a value"))),
    };
    match flag {
        "--rules" => a.rules = Some(value()?.into()),
        "--base" => a.base = Some(value()?),
        "--baseline" => a.baseline = Some(value()?.into()),
        "--path" => a.path = Some(value()?),
        "--facts" => a.facts.push(value()?.into()),
        "--scip" => a.scip.push(value()?.into()),
        "--rules-hash" => a.rules_hash = Some(value()?),
        "--out" => a.out_path = Some(value()?.into()),
        "--pack" => a.packs.push(value()?),
        "--rev" => a.rev = Some(value()?),
        "--dir" => a.dir = Some(value()?),
        "--catalog" => a.catalog = Some(value()?.into()),
        "--sha256" => a.sha256 = Some(value()?.to_ascii_lowercase()),
        "--force" => a.force = true,
        "--list-packs" => a.list_packs = true,
        "--format" => set_format(a, &value()?)?,
        "--profile" => a.profile = Some(Profile::parse(&value()?).map_err(Failure::Usage)?),
        "--baseline-mode" => {
            a.baseline_mode = Some(BaselineMode::parse(&value()?).map_err(Failure::Usage)?);
        }
        "--max-memory-mb" => a.max_memory_mb = Some(number(flag, &value()?)?),
        "--commits" => a.commits = Some(number(flag, &value()?)?),
        "--trace" => a.trace = true,
        "--limit" => a.limit = Some(number(flag, &value()?)?),
        "--dry-run" => a.draft.dry_run = true,
        _ if Draft::takes(flag) => a.draft.set(flag, &value()?).map_err(Failure::Usage)?,
        "--history" => a.history = true,
        "--accept" => a.accept.push(value()?),
        "--engine" => only_rust(&value()?)?,
        "--verify-rules" => a.verify_rules = true,
        "--json" => a.json = true,
        "-v" | "--verbose" => a.verbose = true,
        "--errors-only" => a.errors_only = true,
        "--compact" => a.compact = true,
        "--budget" => a.budget = Some(number(flag, &value()?)?),
        "--rule" => a.test_rule = Some(value()?),
        "--no-examples" => a.no_examples = true,
        "--no-cache" => a.no_cache = true,
        "--no-baseline" => a.no_baseline = true,
        "--no-server" => a.no_server = true,
        "--color" => a.color = color(&value()?)?,
        "-h" | "--help" => return Err(Failure::Help(Some(a.cmd.clone()))),
        s => return Err(Failure::Usage(unknown_option(s))),
    }
    Ok(())
}

fn set_format(a: &mut Args, fmt: &str) -> Result<(), Failure> {
    if !matches!(fmt, "text" | "json" | "sarif" | "gcc") {
        return Err(Failure::Usage(format!(
            "--format takes text, json, sarif or gcc, not `{fmt}`"
        )));
    }
    a.json = fmt == "json";
    a.format = Some(fmt.into());
    Ok(())
}

/// Whether `x`, an argument of `cmd` that is no option, names something other than the root.
fn is_name(cmd: &str, x: &str) -> bool {
    match cmd {
        "connect" => connect::TARGETS.contains(&x),
        "hook" | "pack" => true,
        "rule" => x == "new",
        // A question has parts in parentheses. A directory hardly does.
        "query" => x.contains('('),
        "explain" | "facts" => !x.contains('/') && !x.starts_with('.'),
        _ => false,
    }
}

pub fn parse(argv: &[String]) -> Result<Args, Failure> {
    let mut it = argv.iter();
    let cmd = match it.next().map(String::as_str) {
        None => "status",
        Some("help" | "-h" | "--help") => return Err(Failure::Help(it.next().cloned())),
        Some("-V" | "--version" | "version") => return Err(Failure::Version),
        Some(cmd) if is_command(cmd) => cmd,
        Some(cmd) => return Err(Failure::Usage(unknown_command(cmd))),
    };
    let mut a = Args {
        cmd: cmd.into(),
        root: PathBuf::from("."),
        ..Default::default()
    };
    let mut has_root = false;
    while let Some(x) = it.next() {
        if let Some((flag, value)) = x.split_once('=').filter(|(f, _)| f.starts_with("--")) {
            let mut value = [value.to_string()];
            let mut value = value.iter_mut().map(|v| &*v);
            apply_flag(&mut a, flag, &mut value)?;
            if value.next().is_some() {
                return Err(Failure::Usage(format!("{flag} takes no value")));
            }
        } else if x.starts_with('-') {
            apply_flag(&mut a, x, &mut it)?;
        } else if is_name(cmd, x) {
            a.names.push(x.clone());
        } else if !has_root {
            a.root = PathBuf::from(x);
            has_root = true;
        } else {
            return Err(Failure::Usage(format!(
                "one path is enough: what is `{x}`?"
            )));
        }
    }
    Ok(a)
}
