//! Git and CI targets for `grasp connect`: pre-commit hook, GitHub Actions, and GitLab CI.

use super::{Done, read, top, write};
use crate::cli::{Failure, find_rules, load};
use crate::json_parse::Value;
use crate::options::Args;
use crate::source;
use crate::text::short;
use std::path::{Path, PathBuf};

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

/// `text` as one word of a shell command.
pub(super) fn word(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-".contains(c);
    match text.chars().all(plain) && !text.starts_with('-') {
        true => text.into(),
        false => format!("'{}'", text.replace('\'', r"'\''")),
    }
}

/// `text` as a value in YAML, where many a character would end it.
pub(super) fn yaml(text: &str) -> String {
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

fn hook_file(root: &Path) -> Option<PathBuf> {
    let dir = source::git(root, &["rev-parse", "--git-path", "hooks"]).ok()?;
    let dir = String::from_utf8_lossy(&dir).trim().to_string();
    Some(root.join(dir).join("pre-commit"))
}

pub(super) fn git_connected(root: &Path) -> bool {
    let ways = [".husky/pre-commit", ".pre-commit-config.yaml"];
    let ways = ways.iter().map(|w| top(root).0.join(w));
    let mut files = ways.chain(hook_file(root));
    files.any(|f| read(&f).contains("grasp check"))
}

pub(super) fn github_connected(root: &Path) -> bool {
    std::fs::read_dir(top(root).0.join(".github/workflows"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|f| read(&f.path()).contains("/grasp@"))
}

pub(super) fn gitlab_connected(root: &Path) -> bool {
    read(&top(root).0.join(".gitlab-ci.yml")).contains("grasp check")
}

pub(super) fn git(root: &Path) -> Result<Done, Failure> {
    let Some(file) = hook_file(root) else {
        return Err(Failure::Other("this is not a git repository".into()));
    };
    if git_connected(root) {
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

pub(super) fn github(a: &Args, root: &Path) -> Result<Done, Failure> {
    if github_connected(root) {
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
pub(super) fn gitlab(a: &Args, root: &Path) -> Result<Done, Failure> {
    if gitlab_connected(root) {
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
