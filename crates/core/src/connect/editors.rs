//! Editor and MCP targets for `grasp connect`: Cursor, Codex, GitHub Copilot, and `.mcp.json`.

use super::{Done, MARK, SECTION, agents, append_section, object, read, text_of, top, write};
use crate::cli::Failure;
use crate::json_edit;
use crate::json_parse::{self, Value};
use crate::text::short;
use std::path::{Path, PathBuf};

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

const CODEX_MCP: &str = "\
[mcp_servers.grasp]
command = \"grasp\"
args = [\"mcp\"]
";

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

pub(super) fn has_mcp_server(path: &Path) -> bool {
    json_parse::parse(&read(path))
        .ok()
        .and_then(|v| {
            v.get("mcpServers")?
                .get("grasp")?
                .get("command")?
                .as_str()
                .map(str::to_owned)
        })
        .is_some()
}

/// What `.codex/config.toml` already says about `mcp_servers`.
enum CodexToml {
    Missing,
    HasGrasp,
    Unsupported,
}

fn inspect_codex_toml(text: &str) -> CodexToml {
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let code = line.split('#').next().unwrap_or("").trim();
        if let Some(hdr) = code.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let parts: Vec<&str> = hdr
                .split('.')
                .map(|p| p.trim().trim_matches(['"', '\'']))
                .collect();
            if parts == ["mcp_servers", "grasp"] {
                return CodexToml::HasGrasp;
            }
        } else if let Some((lhs, _)) = code.split_once('=') {
            let lhs = lhs.trim().replace(['"', '\'', ' '], "");
            if lhs == "mcp_servers" || lhs == "mcp_servers.grasp" {
                return CodexToml::Unsupported;
            }
        }
    }
    CodexToml::Missing
}

pub(super) fn cursor_connected(root: &Path) -> bool {
    read(&cursor_rule_file(root)).contains(MARK) && has_mcp_server(&cursor_mcp_file(root))
}

pub(super) fn codex_connected(root: &Path) -> bool {
    read(&root.join("AGENTS.md")).contains(MARK)
        && matches!(
            inspect_codex_toml(&read(&codex_config_file(root))),
            CodexToml::HasGrasp
        )
}

pub(super) fn copilot_connected(root: &Path) -> bool {
    read(&copilot_file(root)).contains(MARK)
}

pub(super) fn mcp_connected(root: &Path) -> bool {
    has_mcp_server(&mcp_file(root))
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
    if json_parse::parse(&old)
        .ok()
        .and_then(|v| v.get("mcpServers")?.get("grasp").cloned())
        .is_some()
    {
        return Ok(Done::ByHand(format!(
            "mcpServers.grasp in {} has an unexpected value",
            short(&file)
        )));
    }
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

pub(super) fn cursor(root: &Path) -> Result<Done, Failure> {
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

pub(super) fn codex(root: &Path) -> Result<Done, Failure> {
    let mut wrote = vec![];
    let cfg = codex_config_file(root);
    let old = text_of(&cfg)?;
    match inspect_codex_toml(&old) {
        CodexToml::Unsupported => {
            return Ok(Done::ByHand(format!(
                "cannot safely edit inline mcp_servers in {}",
                short(&cfg)
            )));
        }
        CodexToml::HasGrasp => {}
        CodexToml::Missing => {
            let gap = match (old.is_empty(), old.ends_with('\n')) {
                (true, _) => "",
                (_, true) => "\n",
                _ => "\n\n",
            };
            write(&cfg, &format!("{old}{gap}{CODEX_MCP}"))?;
            wrote.push(cfg);
        }
    }
    if let Done::Wrote(files) = agents(root.join("AGENTS.md"))? {
        wrote.extend(files);
    }
    Ok(match wrote.is_empty() {
        true => Done::Already,
        false => Done::Wrote(wrote),
    })
}

pub(super) fn copilot(root: &Path) -> Result<Done, Failure> {
    let (repo_root, within) = top(root);
    let file = repo_root.join(".github/copilot-instructions.md");
    if within.is_empty() {
        return agents(file);
    }
    let section = SECTION
        .replace("`.grasp/`", &format!("`{within}/.grasp/`"))
        .replace(
            "`grasp check --base auto`",
            &format!("`grasp check --base auto {within}`"),
        );
    append_section(file, MARK, &section)
}

pub(super) fn mcp(root: &Path) -> Result<Done, Failure> {
    add_mcp_server(mcp_file(root))
}
