//! `grasp hook`: what Claude Code runs after each edit and before it finishes. It is told of a
//! broken rule while it still works on the file.

use crate::cli::{self, Failure};
use crate::connect::main_branch;
use crate::json::Json;
use crate::json_parse::{self, Value};
use crate::options::Args;
use crate::source;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Exit code by which a hook hands its error output to the agent.
const TELL_AGENT: i32 = 2;

const ASK: &str = "grasp: this breaks a rule. Fix the code, not the rules or the baseline.\n\n";

/// Where the branch left the main one, so that rules about change see all of it.
pub fn base(root: &Path) -> Option<String> {
    let git = |args: &[&str]| {
        let out = source::git(root, args).ok()?;
        let out = String::from_utf8_lossy(&out).trim().to_string();
        (!out.is_empty()).then_some(out)
    };
    let main = main_branch(root);
    git(&["merge-base", "HEAD", &format!("origin/{main}")])
        .or_else(|| git(&["merge-base", "HEAD", &main]))
        .or_else(|| git(&["rev-parse", "--verify", "HEAD"]))
}

/// Run as `grasp hook edit` or `grasp hook stop`, with what the agent did on `input`.
pub fn run(
    a: &Args,
    input: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<i32, Failure> {
    let edit = match a.names.first().map(String::as_str) {
        Some("edit") => true,
        Some("stop") => false,
        _ => return Err(Failure::Usage("grasp hook takes edit or stop".into())),
    };
    let mut text = String::new();
    input.read_to_string(&mut text)?;
    let event = json_parse::parse(&text).unwrap_or(Value::Null);
    let root = match event.get("cwd").and_then(Value::as_str) {
        Some(dir) if a.root == Path::new(".") => PathBuf::from(dir),
        _ => a.root.clone(),
    };
    let Some(rules) = a.rules.clone().or_else(|| cli::find_rules(&root)) else {
        return Ok(0); // no rules, nothing to say
    };
    let root = rules
        .parent()
        .filter(|_| a.rules.is_none())
        .unwrap_or(&root);
    let file = event.get("tool_input").and_then(|i| i.get("file_path"));
    let file = file.and_then(Value::as_str);
    let of_rules = |f: &str| Path::new(f).starts_with(&rules);
    let of_code = |f: &str| {
        let within = Path::new(f).strip_prefix(root).unwrap_or(Path::new(f));
        within.is_relative() && source::wanted(&within.to_string_lossy(), &[])
    };
    if edit && file.is_some_and(|f| !of_code(f) && !of_rules(f)) {
        return Ok(0);
    }
    let check = Args {
        cmd: "check".into(),
        root: root.to_path_buf(),
        rules: Some(rules.clone()),
        base: base(root),
        // Warnings can wait until the agent is done.
        errors_only: edit,
        color: Some(false),
        ..Args::default()
    };
    let mut said = vec![];
    let code = match cli::run(&check, &mut said, None) {
        Ok(code) => code,
        Err(Failure::Rules(e)) => {
            writeln!(said, "the rules are not valid\n{e}")?;
            2
        }
        Err(e) => return Err(e),
    };
    if code != 1 && code != 2 {
        return Ok(0);
    }
    if event.get("stop_hook_active").and_then(Value::as_bool) == Some(true) {
        // It was told and could not fix it: a human should look, rather than it trying forever.
        let message = "grasp check still fails: the agent was let go without fixing it";
        let message = Json::obj([("systemMessage", Json::Str(message.into()))]);
        writeln!(out, "{}", message.dump_compact())?;
        return Ok(0);
    }
    err.write_all(ASK.as_bytes())?;
    err.write_all(&said)?;
    Ok(TELL_AGENT)
}
