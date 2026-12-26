//! External JSONL facts for `external(Pred, Arity)` declarations.
//!
//! Each line is either a header `{"commit": "<sha>"}` or a fact
//! `{"fact": "covered", "args": ["src/a.py", 120]}`. When a header commit does not match the
//! repository's current HEAD, the file's facts are treated as stale and ignored so rules that
//! depend on them report unknown instead of silently passing.

use crate::json_parse::{self, Value};
use grasp_link::q;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

/// Facts from outside the source tree: which there are, which predicates that covers, and
/// what was wrong with their files.
#[derive(Default)]
pub(crate) struct ExternalData {
    pub facts: Vec<String>,
    pub provided: Vec<String>,
    pub warnings: Vec<String>,
}

fn render_arg(v: &Value) -> Result<String, String> {
    match v {
        Value::Num(text) => {
            let n = v
                .as_int()
                .ok_or_else(|| format!("external fact number must be an integer: `{text}`"))?;
            let n = i32::try_from(n)
                .map_err(|_| format!("external fact integer {n} out of 32-bit range"))?;
            Ok(n.to_string())
        }
        Value::Bool(b) => Ok(if *b { "1" } else { "0" }.into()),
        Value::Null => Ok("none".into()),
        Value::Str(s) => {
            if s.contains('\0') {
                return Err("external fact string contains NUL".into());
            }
            Ok(q(s))
        }
        Value::Arr(_) | Value::Obj(_) => Err("external fact arguments must be scalar".into()),
    }
}

fn head_commit(root: &Path) -> Option<String> {
    let out = Command::new("git")
        .args(["-C", &root.to_string_lossy(), "rev-parse", "HEAD"])
        .output()
        .ok()?;
    out.status
        .success()
        .then_some(())
        .and_then(|()| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub type Parsed = (Vec<String>, Vec<String>, Option<String>);

fn parse_provides(
    label: &str,
    line_no: usize,
    prov: &Value,
    declared: &BTreeMap<String, usize>,
    preds: &mut Vec<String>,
) -> Result<(), String> {
    let names: Vec<&str> = match prov {
        Value::Str(p) => vec![p.as_str()],
        Value::Arr(xs) => xs
            .iter()
            .map(|x| match x {
                Value::Str(p) => Ok(p.as_str()),
                _ => Err(format!(
                    "{label}:{line_no}: \"provides\" entries must be strings"
                )),
            })
            .collect::<Result<_, _>>()?,
        _ => {
            return Err(format!(
                "{label}:{line_no}: \"provides\" must be a string or array of strings"
            ));
        }
    };
    for p in names {
        if !declared.contains_key(p) {
            return Err(format!(
                "{label}:{line_no}: undeclared external predicate `{p}`"
            ));
        }
        if !preds.iter().any(|x| x == p) {
            preds.push(p.to_string());
        }
    }
    Ok(())
}

pub fn load_jsonl(
    label: &str,
    text: &str,
    head: Option<&str>,
    declared: &BTreeMap<String, usize>,
) -> Result<Parsed, String> {
    let mut mine = vec![];
    let mut preds = vec![];
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let map = json_parse::parse(trimmed).map_err(|e| format!("{label}:{}: {e}", idx + 1))?;
        if map.as_obj().is_none() {
            return Err(format!("{label}:{}: expected JSON object", idx + 1));
        }
        if let Some(Value::Str(commit)) = map.get("commit") {
            let valid_commit = !commit.is_empty()
                && commit.len() >= 7
                && commit.bytes().all(|b| b.is_ascii_hexdigit());
            let matches = valid_commit
                && head.is_some_and(|h| h.starts_with(commit) || commit.starts_with(h));
            if !matches {
                return Ok((
                    vec![],
                    vec![],
                    Some(format!(
                        "{label}: external facts are for commit {commit}, HEAD is {}",
                        head.unwrap_or("unknown")
                    )),
                ));
            }
            continue;
        }
        if let Some(prov) = map.get("provides") {
            parse_provides(label, idx + 1, prov, declared, &mut preds)?;
            continue;
        }
        let Some(Value::Str(pred)) = map.get("fact") else {
            return Err(format!(
                "{label}:{}: missing \"fact\", \"provides\", or \"commit\"",
                idx + 1
            ));
        };
        let Some(Value::Arr(args)) = map.get("args") else {
            return Err(format!("{label}:{}: missing \"args\" array", idx + 1));
        };
        let Some(&want) = declared.get(pred) else {
            return Err(format!(
                "{label}:{}: undeclared external predicate `{pred}/{}`",
                idx + 1,
                args.len()
            ));
        };
        if args.len() != want {
            return Err(format!(
                "{label}:{}: `{pred}` expects {want} arguments, got {}",
                idx + 1,
                args.len()
            ));
        }
        let rendered: Vec<String> = args
            .iter()
            .map(render_arg)
            .collect::<Result<_, _>>()
            .map_err(|e| format!("{label}:{}: {e}", idx + 1))?;
        mine.push(if rendered.is_empty() {
            pred.clone()
        } else {
            format!("{pred}({})", rendered.join(","))
        });
        if !preds.contains(pred) {
            preds.push(pred.clone());
        }
    }
    Ok((mine, preds, None))
}

/// Read JSONL external fact files, checking each against `declared` and optional `commit`.
pub(crate) fn load_files(
    root: &Path,
    paths: &[std::path::PathBuf],
    declared: &BTreeMap<String, usize>,
) -> Result<ExternalData, String> {
    let head = head_commit(root);
    let mut out = ExternalData::default();
    for path in paths {
        let label = path.display().to_string();
        let text = std::fs::read_to_string(path).map_err(|e| format!("{label}: {e}"))?;
        let (mine, preds, warn) = load_jsonl(&label, &text, head.as_deref(), declared)?;
        if let Some(w) = warn {
            out.warnings.push(w);
        } else {
            out.facts.extend(mine);
            out.provided.extend(preds);
        }
    }
    Ok(out)
}
