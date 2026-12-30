//! `grasp connect`: have a coding agent, git and CI run grasp. Adds to what is there, and says
//! what it did.

mod ci;

pub use ci::main_branch;

use crate::cli::{Failure, find_rules, rules_dir};
use crate::json_edit;
use crate::json_parse::{self, Value};
use crate::options::Args;
use crate::source;
use crate::style::Style;
use crate::text::short;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const TARGETS: [&str; 9] = [
    "claude", "cursor", "codex", "copilot", "agents", "mcp", "git", "github", "gitlab",
];

/// What each target does once connected.
fn does(target: &str) -> &'static str {
    match target {
        "claude" => "Claude Code hears of a broken rule after each edit, and cannot finish on one",
        "cursor" => "Cursor reads the rules and has grasp's MCP tools",
        "codex" => "Codex reads AGENTS.md and has grasp's MCP tools",
        "copilot" => "GitHub Copilot reads the rules before suggesting edits",
        "agents" => "AGENTS.md tells every agent where the rules are",
        "mcp" => ".mcp.json offers spec, check, explain and test over MCP",
        "git" => "no commit that breaks a rule",
        "github" => "no pull request that breaks a rule",
        _ => "no merge request that breaks a rule",
    }
}

const MARK: &str = "<!-- grasp -->";
const SECTION: &str = "\
<!-- grasp -->
## Code rules

The rules for this codebase are in `.grasp/`, and grasp checks them.

- Before you edit a file, read its rules with `grasp spec --path FILE --compact`
- After you edit, run `grasp check --base auto`. Fix the code, not the rules.
- Leave `.grasp/baseline.lp` alone: a human decides what is accepted. If a rule is wrong, change
  it together with an example that shows the case, and say so.
";

const CURSOR_RULE: &str = "\
---
description: Enforce repository code rules checked by grasp
alwaysApply: true
---

<!-- grasp -->
## Code rules

The rules for this codebase are in `.grasp/`, and grasp checks them.

- Before you edit a file, read its rules with `grasp spec --path FILE --compact` (or the `grasp_spec` MCP tool)
- After you edit, run `grasp check --base auto` (or the `grasp_check` MCP tool). Fix the code, not the rules.
- Leave `.grasp/baseline.lp` alone: a human decides what is accepted. If a rule is wrong, change
  it together with an example that shows the case, and say so.
";

const CODEX_MCP_HEADER: &str = "[mcp_servers.grasp]";
const CODEX_MCP: &str = "\
[mcp_servers.grasp]
command = \"grasp\"
args = [\"mcp\"]
";

/// What came of connecting something.
pub(super) enum Done {
    Already,
    /// The files written.
    Wrote(Vec<PathBuf>),
    /// What the user has to do.
    ByHand(String),
}

pub fn run(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let s = Style::of(a);
    if a.names.is_empty() {
        let rules = find_rules(&a.root);
        let root = rules.as_deref().and_then(Path::parent).unwrap_or(&a.root);
        for t in TARGETS {
            let on = connected(root, t);
            let state = match on {
                true => s.good(&format!("{:<5}", "on")),
                false => s.dim(&format!("{:<5}", "off")),
            };
            writeln!(out, "{state}{} {}", s.place(&format!("{t:<8}")), does(t))?;
        }
        writeln!(out, "\nTurn one on with grasp connect NAME")?;
        return Ok(0);
    }
    let rules = rules_dir(a)?;
    let root = rules
        .parent()
        .filter(|_| a.rules.is_none())
        .unwrap_or(&a.root);
    for t in &a.names {
        let done = match t.as_str() {
            "claude" => claude(root)?,
            "cursor" => cursor(root)?,
            "codex" => codex(root)?,
            "copilot" => copilot(root)?,
            "agents" => agents(agents_file(root))?,
            "mcp" => mcp(root)?,
            "git" => ci::git(root)?,
            "github" => ci::github(a, root)?,
            _ => ci::gitlab(a, root)?,
        };
        match done {
            Done::Already => writeln!(out, "{} is connected already", s.place(t))?,
            Done::Wrote(files) => {
                writeln!(out, "{} {}: {}", s.good("Connected"), s.place(t), does(t))?;
                for f in files {
                    writeln!(out, "  {}", s.dim(&format!("changed {}", short(&f))))?;
                }
            }
            Done::ByHand(what) => writeln!(out, "{} {}: {what}", s.caution("Not done"), t)?,
        }
    }
    Ok(0)
}

/// What a file says, as far as it tells whether something is connected.
pub(super) fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// The text of a file that is to be written anew, or nothing when there is none. One that cannot
/// be read is left alone: it would lose what is in it.
fn text_of(path: &Path) -> Result<String, Failure> {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            let e = format!("cannot read {}: {e}", short(path));
            Err(Failure::Other(e))
        }
        done => Ok(done.unwrap_or_default()),
    }
}

pub(super) fn write(path: &Path, text: &str) -> Result<(), Failure> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, text)?;
    Ok(())
}

fn settings(root: &Path) -> PathBuf {
    root.join(".claude/settings.json")
}

/// The file that Claude Code reads: AGENTS.md where CLAUDE.md passes it on.
fn claude_file(root: &Path) -> PathBuf {
    let claude = root.join("CLAUDE.md");
    match read(&claude).contains("AGENTS.md") {
        true => root.join("AGENTS.md"),
        false => claude,
    }
}

/// The file that other agents read, or Claude Code's where it is the only one.
fn agents_file(root: &Path) -> PathBuf {
    let (agents, claude) = (root.join("AGENTS.md"), root.join("CLAUDE.md"));
    match claude.is_file() && !agents.is_file() {
        true => claude,
        false => agents,
    }
}

fn cursor_rule_file(root: &Path) -> PathBuf {
    root.join(".cursor/rules/grasp.mdc")
}

fn cursor_mcp_file(root: &Path) -> PathBuf {
    root.join(".cursor/mcp.json")
}

fn codex_config_file(root: &Path) -> PathBuf {
    root.join(".codex/config.toml")
}

fn copilot_file(root: &Path) -> PathBuf {
    top(root).0.join(".github/copilot-instructions.md")
}

fn mcp_file(root: &Path) -> PathBuf {
    root.join(".mcp.json")
}

/// The repository `root` is in, and where in it that is.
pub(super) fn top(root: &Path) -> (PathBuf, String) {
    let within = source::git(root, &["rev-parse", "--show-prefix"]).unwrap_or_default();
    let within = String::from_utf8_lossy(&within)
        .trim()
        .trim_end_matches('/')
        .to_string();
    let up = within
        .split('/')
        .filter(|part| !part.is_empty())
        .map(|_| "..");
    (up.fold(root.to_path_buf(), |dir, up| dir.join(up)), within)
}

/// What is connected.
pub fn on(root: &Path) -> impl Iterator<Item = &'static str> {
    TARGETS.into_iter().filter(|t| connected(root, t))
}

fn has_mcp_server(path: &Path) -> bool {
    json_parse::parse(&read(path))
        .ok()
        .and_then(|v| v.get("mcpServers")?.get("grasp").cloned())
        .is_some()
}

fn connected(root: &Path, target: &str) -> bool {
    match target {
        "claude" => read(&settings(root)).contains("grasp hook"),
        "cursor" => {
            read(&cursor_rule_file(root)).contains(MARK) && has_mcp_server(&cursor_mcp_file(root))
        }
        "codex" => {
            read(&root.join("AGENTS.md")).contains(MARK)
                && read(&codex_config_file(root)).contains(CODEX_MCP_HEADER)
        }
        "copilot" => read(&copilot_file(root)).contains(MARK),
        "agents" => read(&agents_file(root)).contains(MARK),
        "mcp" => has_mcp_server(&mcp_file(root)),
        "git" => ci::git_connected(root),
        "gitlab" => ci::gitlab_connected(root),
        _ => ci::github_connected(root),
    }
}

/// Append `section` to `file` when `mark` is not there yet.
fn append_section(file: PathBuf, mark: &str, section: &str) -> Result<Done, Failure> {
    let old = text_of(&file)?;
    if old.contains(mark) {
        return Ok(Done::Already);
    }
    let gap = match (old.is_empty(), old.ends_with('\n')) {
        (true, _) => "",
        (_, true) => "\n",
        _ => "\n\n",
    };
    write(&file, &format!("{old}{gap}{section}"))?;
    Ok(Done::Wrote(vec![file]))
}

/// Tell agents about the rules in `file`.
fn agents(file: PathBuf) -> Result<Done, Failure> {
    append_section(file, MARK, SECTION)
}

fn object(items: Vec<(&str, Value)>) -> Value {
    Value::Obj(items.into_iter().map(|(k, v)| (k.into(), v)).collect())
}

fn mcp_server_value() -> Value {
    object(vec![
        ("command", Value::Str("grasp".into())),
        ("args", Value::Arr(vec![Value::Str("mcp".into())])),
    ])
}

/// Add `"grasp": {"command": "grasp", "args": ["mcp"]}` under `mcpServers` in `file`.
fn add_mcp_server(file: PathBuf) -> Result<Done, Failure> {
    if has_mcp_server(&file) {
        return Ok(Done::Already);
    }
    let old = text_of(&file)?;
    let seed = match old.trim() {
        "" => "{}\n",
        _ => &old,
    };
    let Some(text) = json_edit::set(seed, &["mcpServers"], "grasp", mcp_server_value()) else {
        return Ok(Done::ByHand(format!(
            "cannot make sense of {}",
            short(&file)
        )));
    };
    write(&file, &text)?;
    Ok(Done::Wrote(vec![file]))
}

/// What runs grasp where it is installed. The settings are shared, so elsewhere it does nothing.
fn hook_command(event: &str) -> String {
    let there = "command -v grasp >/dev/null";
    format!("PATH=$PATH:~/.local/bin; if {there}; then grasp hook {event}; fi")
}

fn hook(event: &str) -> Value {
    let command = object(vec![
        ("type", Value::Str("command".into())),
        ("command", Value::Str(hook_command(event))),
    ]);
    let mut items = vec![("hooks", Value::Arr(vec![command]))];
    if event == "edit" {
        items.insert(0, ("matcher", Value::Str("Edit|Write|MultiEdit".into())));
    }
    object(items)
}

const HOOKS: [(&str, &str); 2] = [("PostToolUse", "edit"), ("Stop", "stop")];

/// Add grasp's hooks to the settings of Claude Code, whatever else is in them.
fn add_hooks(text: &str) -> Option<String> {
    let mut out = match text.trim() {
        "" => "{}\n".to_string(),
        _ => text.to_string(),
    };
    for (event, name) in HOOKS {
        out = json_edit::add(&out, &["hooks", event], vec![hook(name)])?;
    }
    let all = json_parse::parse(&out).ok()?;
    let denied = all.get("permissions").and_then(|p| p.get("deny"));
    let denied = denied.and_then(Value::as_arr).unwrap_or_default();
    let mut new: Vec<Value> = ["Edit", "Write"]
        .map(|t| Value::Str(format!("{t}(**/.grasp/baseline.lp)")))
        .into();
    new.retain(|rule| !denied.contains(rule));
    match new.is_empty() {
        true => Some(out),
        false => json_edit::add(&out, &["permissions", "deny"], new),
    }
}

/// The settings with the commands that grasp 0.8.0 and older wrote as they are now: those fail for
/// everyone who has not installed it.
fn renew_hooks(text: &str) -> String {
    HOOKS.iter().fold(text.to_string(), |text, (event, name)| {
        let path = ["hooks", event, "*", "hooks", "*", "command"];
        let old = format!("grasp hook {name}");
        json_edit::replace(&text, &path, &old, &hook_command(name))
    })
}

fn claude(root: &Path) -> Result<Done, Failure> {
    let mut wrote = vec![];
    let file = settings(root);
    if !connected(root, "claude") {
        let Some(text) = add_hooks(&text_of(&file)?) else {
            return Ok(Done::ByHand(format!(
                "cannot make sense of {}",
                short(&file)
            )));
        };
        write(&file, &text)?;
        wrote.push(file);
    } else {
        let old = text_of(&file)?;
        let new = renew_hooks(&old);
        if new != old {
            write(&file, &new)?;
            wrote.push(file);
        }
    }
    // The hooks say when a rule is broken; this says where to read them before.
    if let Done::Wrote(files) = agents(claude_file(root))? {
        wrote.extend(files);
    }
    Ok(match wrote.is_empty() {
        true => Done::Already,
        false => Done::Wrote(wrote),
    })
}

fn cursor(root: &Path) -> Result<Done, Failure> {
    let mut wrote = vec![];
    match add_mcp_server(cursor_mcp_file(root))? {
        Done::ByHand(msg) => return Ok(Done::ByHand(msg)),
        Done::Wrote(files) => wrote.extend(files),
        Done::Already => {}
    }
    let rule = cursor_rule_file(root);
    if !read(&rule).contains(MARK) {
        let old = text_of(&rule)?;
        if old.is_empty() {
            write(&rule, CURSOR_RULE)?;
            wrote.push(rule);
        } else if let Done::Wrote(files) = append_section(rule, MARK, SECTION)? {
            wrote.extend(files);
        }
    }
    Ok(match wrote.is_empty() {
        true => Done::Already,
        false => Done::Wrote(wrote),
    })
}

fn codex(root: &Path) -> Result<Done, Failure> {
    let mut wrote = vec![];
    if let Done::Wrote(files) = agents(root.join("AGENTS.md"))? {
        wrote.extend(files);
    }
    if let Done::Wrote(files) =
        append_section(codex_config_file(root), CODEX_MCP_HEADER, CODEX_MCP)?
    {
        wrote.extend(files);
    }
    Ok(match wrote.is_empty() {
        true => Done::Already,
        false => Done::Wrote(wrote),
    })
}

fn copilot(root: &Path) -> Result<Done, Failure> {
    agents(copilot_file(root))
}

fn mcp(root: &Path) -> Result<Done, Failure> {
    add_mcp_server(mcp_file(root))
}

#[cfg(test)]
mod tests {
    use super::ci::{word, yaml};
    use super::*;

    #[test]
    fn a_directory_is_one_word_wherever_it_is_written() {
        assert_eq!(word("./api"), "./api");
        assert_eq!(word("./it's here"), r"'./it'\''s here'");
        assert_eq!(yaml("release/1.x"), "release/1.x");
        assert_eq!(yaml("a: b"), "\"a: b\"");
        assert_eq!(yaml("1.0"), "\"1.0\"");
        assert_eq!(yaml("Null"), "\"Null\"");
    }

    #[test]
    fn hooks_are_added_to_what_is_there() {
        let old = r#"{"model": "x", "hooks": {"Stop": [{"hooks": []}]}, "n": 3}"#;
        let new = add_hooks(old).unwrap();
        let v = json_parse::parse(&new).unwrap();
        assert_eq!(v.get("model").and_then(Value::as_str), Some("x"));
        assert_eq!(v.get("n").and_then(Value::as_int), Some(3));
        let stop = v.get("hooks").and_then(|h| h.get("Stop"));
        assert_eq!(stop.and_then(Value::as_arr).map(<[Value]>::len), Some(2));
        assert!(new.contains("grasp hook edit; fi\"") && new.contains("\"n\": 3"));
        assert_eq!(renew_hooks(&new), new);
        // What older versions wrote becomes the same.
        let plain = |name: &str| (hook_command(name), format!("grasp hook {name}"));
        let [edit, stop] = ["edit", "stop"].map(plain);
        let before = new.replace(&edit.0, &edit.1).replace(&stop.0, &stop.1);
        assert_ne!(before, new);
        assert_eq!(renew_hooks(&before), new);
        assert_eq!(add_hooks("[1]"), None);
        assert_eq!(add_hooks("{\"hooks\": 1}"), None);
    }
}
