//! `grasp hook`: what Claude Code runs after each edit and before it finishes. It is told of a
//! broken rule while it still works on the file.

use crate::cli::{self, Failure};
use crate::connect::main_branch;
use crate::json::Json;
use crate::json_parse::{self, Value};
use crate::options::Args;
use crate::project;
use crate::source;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Exit code by which a hook hands its error output to the agent.
const TELL_AGENT: i32 = 2;

const ASK: &str = "grasp: this breaks a rule. Fix the code, not the rules or the baseline. \
    If you did not change that code, leave it and tell the user.\n\n";

/// Where the branch left the main one, so that rules about change see all of it.
pub fn base(root: &Path, rules: Option<&Path>) -> Option<String> {
    let git = |args: &[&str]| {
        let out = source::git(root, args).ok()?;
        let out = String::from_utf8_lossy(&out).trim().to_string();
        (!out.is_empty()).then_some(out)
    };
    // Rules that are not valid say so when they are checked.
    let rules = rules.map(Path::to_path_buf);
    let rules = rules.or_else(|| cli::find_rules(root));
    let set = rules.and_then(|dir| cli::load(&dir).ok());
    let main = main_branch(root, set.and_then(|r| r.base_branch));
    // In full, as a tag of the same name would come first.
    git(&["merge-base", "HEAD", &format!("refs/remotes/origin/{main}")])
        .or_else(|| git(&["merge-base", "HEAD", &format!("refs/heads/{main}")]))
        .or_else(|| git(&["rev-parse", "--verify", "HEAD"]))
}

/// Whether an edit of `file` can change what a check finds. The agent may name the file by way of a
/// symbolic link, while `root` is where the rules were really found.
fn concerns(file: &Path, root: &Path, rules: &Path) -> bool {
    let real = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    [file, &real].into_iter().any(|f| {
        let within = f.strip_prefix(root).unwrap_or(f);
        let of_code = within.is_relative()
            && source::wanted(&within.to_string_lossy(), &[], || source::head(f));
        of_code || f.starts_with(rules)
    })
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
    if edit && file.is_some_and(|f| !concerns(Path::new(f), root, &rules)) {
        return Ok(0);
    }
    let edited = file.filter(|_| edit);
    let edited = edited.and_then(|f| project::within(root, f, true).ok());
    let check = Args {
        cmd: "check".into(),
        root: root.to_path_buf(),
        rules: Some(rules.clone()),
        base: base(root, Some(&rules)),
        // What was there before is not for the agent to fix, nor a reason to interrupt it.
        accept_base: true,
        // Warnings can wait until the agent is done.
        errors_only: edit,
        edited,
        errors_first: true,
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
