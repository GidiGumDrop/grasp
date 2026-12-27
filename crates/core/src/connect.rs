//! `grasp connect`: have a coding agent, git and CI run grasp. Adds to what is there, and says
//! what it did.

use crate::cli::{Failure, find_rules, load, rules_dir};
use crate::json_edit;
use crate::json_parse::{self, Value};
use crate::options::Args;
use crate::source;
use crate::style::Style;
use crate::text::short;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const TARGETS: [&str; 5] = ["claude", "agents", "git", "github", "gitlab"];

/// What each target does once connected.
fn does(target: &str) -> &'static str {
    match target {
        "claude" => "Claude Code hears of a broken rule after each edit, and cannot finish on one",
        "agents" => "AGENTS.md tells every agent where the rules are",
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

const PRE_COMMIT: &str = "\
this repository uses pre-commit. Add to .pre-commit-config.yaml
  - repo: local
    hooks:
      - id: grasp
        name: grasp
        entry: COMMAND
        language: system
        pass_filenames: false";

const WORKFLOW: &str = "\
name: grasp

on:
  pull_request:
  push:
    branches: [BRANCH]

permissions:
  contents: read

jobs:
  check:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0
      - uses: GidiGumDrop/grasp@vVERSION
        with:
          version: vVERSION
          base: ${{ github.event.pull_request.base.sha }}
";

/// What came of connecting something.
enum Done {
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
            "agents" => agents(agents_file(root))?,
            "git" => git(root)?,
            "github" => github(a, root)?,
            _ => gitlab(a, root)?,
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
fn read(path: &Path) -> String {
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

/// `text` as one word of a shell command.
fn word(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-".contains(c);
    match text.chars().all(plain) && !text.starts_with('-') {
        true => text.into(),
        false => format!("'{}'", text.replace('\'', r"'\''")),
    }
}

/// `text` as a value in YAML, where many a character would end it.
fn yaml(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-".contains(c);
    let begins = text.starts_with(|c: char| c.is_ascii_alphabetic());
    // Words that stand for no text.
    let words = ["null", "true", "false", "yes", "no", "on", "off", "y", "n"];
    let word = words.contains(&&*text.to_lowercase());
    match begins && !word && text.chars().all(plain) {
        true => text.into(),
        false => Value::Str(text.into()).pretty(),
    }
}

fn write(path: &Path, text: &str) -> Result<(), Failure> {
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

fn hook_file(root: &Path) -> Option<PathBuf> {
    let dir = source::git(root, &["rev-parse", "--git-path", "hooks"]).ok()?;
    let dir = String::from_utf8_lossy(&dir).trim().to_string();
    Some(root.join(dir).join("pre-commit"))
}

/// The repository `root` is in, and where in it that is.
fn top(root: &Path) -> (PathBuf, String) {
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

fn connected(root: &Path, target: &str) -> bool {
    match target {
        "claude" => read(&settings(root)).contains("grasp hook"),
        "agents" => read(&agents_file(root)).contains(MARK),
        "git" => {
            let ways = [".husky/pre-commit", ".pre-commit-config.yaml"];
            let ways = ways.iter().map(|w| top(root).0.join(w));
            let mut files = ways.chain(hook_file(root));
            files.any(|f| read(&f).contains("grasp check"))
        }
        "gitlab" => read(&top(root).0.join(".gitlab-ci.yml")).contains("grasp check"),
        _ => std::fs::read_dir(top(root).0.join(".github/workflows"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|f| read(&f.path()).contains("/grasp@")),
    }
}

/// Tell agents about the rules in `file`.
fn agents(file: PathBuf) -> Result<Done, Failure> {
    let old = text_of(&file)?;
    if old.contains(MARK) {
        return Ok(Done::Already);
    }
    let gap = match (old.is_empty(), old.ends_with('\n')) {
        (true, _) => "",
        (_, true) => "\n",
        _ => "\n\n",
    };
    write(&file, &format!("{old}{gap}{SECTION}"))?;
    Ok(Done::Wrote(vec![file]))
}

fn object(items: Vec<(&str, Value)>) -> Value {
    Value::Obj(items.into_iter().map(|(k, v)| (k.into(), v)).collect())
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

fn git(root: &Path) -> Result<Done, Failure> {
    let Some(file) = hook_file(root) else {
        return Err(Failure::Other("this is not a git repository".into()));
    };
    if connected(root, "git") {
        return Ok(Done::Already);
    }
    let (top, within) = top(root);
    let command = format!("grasp check --base HEAD{}", argument(&within));
    if top.join(".pre-commit-config.yaml").is_file() {
        return Ok(Done::ByHand(PRE_COMMIT.replace("COMMAND", &command)));
    }
    // Husky's own files are written anew by each install.
    let husky = top.join(".husky");
    let file = if husky.is_dir() {
        husky.join("pre-commit")
    } else {
        file
    };
    if file.exists() {
        return Ok(Done::ByHand(format!(
            "there is a hook already. Add this line to {}\n  {command} || exit 1",
            short(&file)
        )));
    }
    write(&file, &format!("#!/bin/sh\nexec {command}\n"))?;
    let mut mode = std::fs::metadata(&file)?.permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut mode, 0o755);
    std::fs::set_permissions(&file, mode)?;
    Ok(Done::Wrote(vec![file]))
}

/// The branch that work is merged into: the one that the rules name, or else as far as git knows.
pub fn main_branch(root: &Path, named: Option<String>) -> String {
    if let Some(name) = named {
        return name;
    }
    let there = |name: &str| source::git(root, &["rev-parse", "--verify", "--quiet", name]).is_ok();
    let head = source::git(root, &["symbolic-ref", "refs/remotes/origin/HEAD"]);
    let head = head.map(|b| String::from_utf8_lossy(&b).trim().to_string());
    // It can name a branch that is gone.
    let head = head.ok().filter(|h| there(h));
    if let Some(name) = head.and_then(|h| Some(h.strip_prefix("refs/remotes/origin/")?.into())) {
        return name;
    }
    ["main", "master"]
        .iter()
        .find(|b| there(&format!("refs/heads/{b}")))
        .unwrap_or(&"main")
        .to_string()
}

/// The branch for a job of CI. It is written once and then left alone, so not before the rules can
/// say which it is.
fn merged_into(a: &Args, root: &Path) -> Result<String, Failure> {
    let rules = a.rules.clone().or_else(|| find_rules(root));
    let rules = rules.map(|dir| load(&dir)).transpose()?;
    Ok(main_branch(root, rules.and_then(|r| r.base_branch)))
}

fn github(a: &Args, root: &Path) -> Result<Done, Failure> {
    if connected(root, "github") {
        return Ok(Done::Already);
    }
    let (top, within) = top(root);
    let file = top.join(".github/workflows/grasp.yml");
    // What a branch name can have in it that is more than a character in a pattern.
    let branch = merged_into(a, root)?;
    let branch = branch.replace('!', "\\!").replace('+', "\\+");
    // The branch last: its name may have anything in it.
    let mut text = WORKFLOW
        .replace("VERSION", env!("CARGO_PKG_VERSION"))
        .replace("BRANCH", &yaml(&branch));
    if !within.is_empty() {
        let (dir, rules) = (yaml(&within), yaml(&format!("{within}/.grasp")));
        text += &format!("          root: {dir}\n          rules: {rules}\n");
    }
    write(&file, &text)?;
    Ok(Done::Wrote(vec![file]))
}

/// `dir` as an argument of a command: of a relative path, one that begins with `-` is no option.
fn argument(dir: &str) -> String {
    match dir {
        "" => String::new(),
        dir => format!(" {}", word(&format!("./{dir}"))),
    }
}

/// Prints a job, as `.gitlab-ci.yml` has other jobs that it would have to fit in with.
fn gitlab(a: &Args, root: &Path) -> Result<Done, Failure> {
    if connected(root, "gitlab") {
        return Ok(Done::Already);
    }
    let (branch, within) = (merged_into(a, root)?, top(root).1);
    let quote = if branch.contains('"') { '\'' } else { '"' };
    let base = "${CI_MERGE_REQUEST_DIFF_BASE_SHA:-HEAD}";
    let check = "/tmp/grasp/$name/grasp check --no-cache --base";
    let mut check = format!("{check} \"{base}\"{}", argument(&within));
    if word(&within) != within {
        check = yaml(&check);
    }
    // The names in it are those that the release workflow gives.
    Ok(Done::ByHand(format!(
        r#"add this job to .gitlab-ci.yml
grasp:
  image: buildpack-deps:bookworm-scm
  rules:
    - if: $CI_PIPELINE_SOURCE == "merge_request_event"
    - if: $CI_COMMIT_BRANCH == {quote}{branch}{quote}
  variables:
    GIT_DEPTH: "0"
    GRASP_VERSION: v{}
  script:
    - name=grasp-$GRASP_VERSION-$(uname -m)-unknown-linux-gnu
    - url=https://github.com/GidiGumDrop/grasp/releases/download/$GRASP_VERSION
    - mkdir -p /tmp/grasp && cd /tmp/grasp
    - curl -fsSL -O "$url/$name.tar.gz" -O "$url/SHA256SUMS.txt"
    - sha256sum --ignore-missing -c SHA256SUMS.txt
    - tar -xzf "$name.tar.gz"
    - cd "$CI_PROJECT_DIR"
    - {check}"#,
        env!("CARGO_PKG_VERSION")
    )))
}

#[cfg(test)]
mod tests {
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
