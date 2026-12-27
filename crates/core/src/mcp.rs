//! Stdio Model Context Protocol (MCP) server for `grasp`.
//!
//! Speaks newline-delimited JSON-RPC 2.0 on the supplied reader/writer so coding agents
//! (Claude Code, Codex, Cursor, OpenCode) can call `grasp_spec`, `grasp_check`, `grasp_test`,
//! and `grasp_explain` directly as tools without shell hook glue.

use crate::cli::{self, Failure};
use crate::guard::Profile;
use crate::json::Json;
use crate::json_parse::{self, Value};
use crate::options::Args;
use crate::project;
use crate::serve;
use crate::style::Style;
use std::io::{BufRead, Write};
use std::path::PathBuf;

const PROTOCOL_VERSION: &str = "2024-11-05";

/// The arguments of a tool: name, type and what each is.
type Props = &'static [(&'static str, &'static str, &'static str)];

/// Every tool: its name, what it does and what it takes.
const TOOLS: [(&str, &str, Props); 4] = [
    (
        "grasp_spec",
        "Show all grasp code rules and advice that apply to a file before editing it.",
        &[
            ("path", "string", "Repository-relative path to inspect"),
            ("compact", "boolean", "Rank concise guidance by relevance"),
            ("budget", "integer", "Word limit for compact guidance"),
            ("no_examples", "boolean", "Omit compliant code excerpts"),
        ],
    ),
    (
        "grasp_check",
        "Verify repository code against .grasp/ rules. Returns structured JSON with severity, title, why, fix, and snippet.",
        &[
            (
                "base",
                "string",
                "Git revision for change rules (default auto, or HEAD)",
            ),
            (
                "errors_only",
                "boolean",
                "Only fail/report error-severity findings",
            ),
            ("profile", "string", "Profile: fast, balanced, or strict"),
            ("facts", "string", "Optional external JSONL facts file path"),
        ],
    ),
    (
        "grasp_test",
        "Run rules against their good/bad fixture examples.",
        &[("rule", "string", "Only test this rule ID")],
    ),
    (
        "grasp_explain",
        "Explain a rule with examples and findings, or show how all rules are evaluated.",
        &[("rule", "string", "Show this rule ID in detail")],
    ),
];

fn tools_list() -> Json {
    let string = |s: &str| Json::Str(s.into());
    let prop = |(name, ty, says): &(&str, &str, &str)| {
        let about = [("type", string(ty)), ("description", string(says))];
        (name.to_string(), Json::obj(about))
    };
    let tool = |(name, says, props): &(&str, &str, Props)| {
        let props = Json::Obj(props.iter().map(prop).collect());
        let input = [("type", string("object")), ("properties", props)];
        Json::obj([
            ("name", string(name)),
            ("description", string(says)),
            ("inputSchema", Json::obj(input)),
        ])
    };
    Json::obj([("tools", Json::Arr(TOOLS.iter().map(tool).collect()))])
}

/// Whether `tool` takes these arguments. Passing over one would answer another question.
fn check_arguments(tool: &str, args: Option<&Value>) -> Result<(), String> {
    let Some((_, _, props)) = TOOLS.iter().find(|(name, ..)| *name == tool) else {
        return Err(format!("unknown tool `{tool}`"));
    };
    let given = match args {
        None | Some(Value::Null) => return Ok(()),
        Some(args) => args.as_obj().ok_or("`arguments` is not an object")?,
    };
    for (key, value) in given {
        let Some((_, ty, _)) = props.iter().find(|(name, ..)| name == key) else {
            let names: Vec<&str> = props.iter().map(|(name, ..)| *name).collect();
            let names = names.join(", ");
            return Err(format!("{tool} takes {names}, not `{key}`"));
        };
        let fits = match *ty {
            "string" => value.as_str().is_some(),
            "boolean" => value.as_bool().is_some(),
            _ => value.as_int().is_some(),
        };
        if !fits && *value != Value::Null {
            return Err(match &**key {
                "rule" => "expected a rule ID".into(),
                _ => format!("`{key}` takes a {ty}"),
            });
        }
    }
    Ok(())
}

/// The id of a request, which its answer repeats.
fn id_to_json(v: &Value) -> Json {
    match v {
        Value::Num(n) => Json::Num(n.clone()),
        Value::Str(s) => Json::Str(s.clone()),
        _ => Json::Null,
    }
}

fn run_args(base_args: &Args, mut a: Args) -> (i32, String, String) {
    a.root = base_args.root.clone();
    if a.rules.is_none() {
        a.rules = base_args.rules.clone();
    }
    a.no_server = base_args.no_server;
    if serve::can_answer(&a)
        && let Some((code, out, err)) = serve::ask(&a)
    {
        return (
            code,
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        );
    }
    let (mut out, mut err) = (vec![], vec![]);
    let code = match cli::run(&a, &mut out, None) {
        Ok(c) => c,
        Err(f) => serve::report(f, Style::default(), &mut err),
    };
    (
        code,
        String::from_utf8_lossy(&out).into_owned(),
        String::from_utf8_lossy(&err).into_owned(),
    )
}

/// The command that calling the tool `name` stands for.
fn command(base_args: &Args, name: &str, args: Option<&Value>) -> Result<Args, String> {
    check_arguments(name, args)?;
    let args = args.filter(|a| a.as_obj().is_some());
    let get_str = |k: &str| args.and_then(|o| o.get(k)).and_then(Value::as_str);
    let get_bool = |k: &str| {
        args.and_then(|o| o.get(k))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };

    let mut a = Args {
        cmd: match name {
            "grasp_spec" => "spec",
            "grasp_check" => "check",
            "grasp_test" => "test",
            "grasp_explain" => "explain",
            _ => return Err(format!("unknown tool `{name}`")),
        }
        .into(),
        ..Default::default()
    };

    if name == "grasp_spec" {
        a.compact = get_bool("compact");
        let budget = args.and_then(|o| o.get("budget"));
        if let Some(value) = budget.filter(|v| **v != Value::Null) {
            let budget = value.as_int().and_then(|n| usize::try_from(n).ok());
            a.budget = Some(budget.ok_or("budget must be a nonnegative integer")?);
        }
        let path = get_str("path").map(|p| project::within(&base_args.root, p, true));
        a.path = path.transpose()?;
        a.no_examples = get_bool("no_examples");
    } else if matches!(name, "grasp_test" | "grasp_explain") {
        if let Some(id) = get_str("rule") {
            if id.is_empty() {
                return Err("expected a rule ID".into());
            }
            if name == "grasp_test" {
                a.test_rule = Some(id.into());
            } else {
                a.names.push(id.into());
            }
        }
    } else if name == "grasp_check" {
        a.json = true;
        a.base = match get_str("base") {
            Some("auto") | None => crate::hook::base(&base_args.root, base_args.rules.as_deref()),
            Some(rev) => Some(rev.into()),
        };
        a.errors_only = get_bool("errors_only");
        if let Some(p) = get_str("profile") {
            a.profile = Some(Profile::parse(p)?);
        }
        if let Some(f) = get_str("facts") {
            a.facts.push(PathBuf::from(f));
        }
    }
    Ok(a)
}

fn call_tool(base_args: &Args, params: &Value) -> Result<Json, String> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or("missing tool name")?;
    let a = command(base_args, name, params.get("arguments"))?;
    let (code, out, err) = run_args(base_args, a);
    let mut text = out;
    if !err.is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&err);
    }
    let is_error = code == 2 || (name != "grasp_check" && code != 0);
    Ok(Json::obj([
        (
            "content",
            Json::Arr(vec![Json::obj([
                ("type", Json::Str("text".into())),
                ("text", Json::Str(text)),
            ])]),
        ),
        ("isError", Json::Bool(is_error)),
    ]))
}

fn ok_resp(id: Json, result: Json) -> Json {
    Json::obj([
        ("jsonrpc", Json::Str("2.0".into())),
        ("id", id),
        ("result", result),
    ])
}

fn err_resp(id: Json, code: i64, msg: String) -> Json {
    Json::obj([
        ("jsonrpc", Json::Str("2.0".into())),
        ("id", id),
        (
            "error",
            Json::obj([("code", Json::Int(code)), ("message", Json::Str(msg))]),
        ),
    ])
}

/// Handle a single JSON-RPC request line. Returns `None` for notifications (no response required).
pub fn handle_line(base_args: &Args, line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let req = match json_parse::parse(trimmed) {
        Ok(v) => v,
        Err(e) => {
            return Some(err_resp(Json::Null, -32700, format!("parse error: {e}")).dump_compact());
        }
    };
    if req.as_obj().is_none() {
        // A list of requests, which this version of the protocol does not have, among others.
        let e = "a request is one object".into();
        return Some(err_resp(Json::Null, -32600, e).dump_compact());
    }
    let id_val = req.get("id");
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let id = id_val.map(id_to_json);

    // Notifications have no `id`.
    if id.is_none() || method.starts_with("notifications/") {
        return None;
    }
    let id = id?;
    let resp = match method {
        "initialize" => ok_resp(
            id,
            Json::obj([
                ("protocolVersion", Json::Str(PROTOCOL_VERSION.into())),
                ("capabilities", Json::obj([("tools", Json::obj([]))])),
                (
                    "serverInfo",
                    Json::obj([
                        ("name", Json::Str("grasp".into())),
                        ("version", Json::Str(env!("CARGO_PKG_VERSION").into())),
                    ]),
                ),
            ]),
        ),
        "ping" => ok_resp(id, Json::obj([])),
        "tools/list" => ok_resp(id, tools_list()),
        "tools/call" => {
            let params = req.get("params").cloned().unwrap_or(Value::Null);
            match call_tool(base_args, &params) {
                Ok(r) => ok_resp(id, r),
                Err(e) => err_resp(id, -32602, e),
            }
        }
        other => err_resp(id, -32601, format!("method not found: {other}")),
    };
    Some(resp.dump_compact())
}

/// Serve MCP requests line-by-line until EOF.
pub fn run_stdio<R: BufRead, W: Write>(
    base_args: &Args,
    reader: R,
    writer: &mut W,
) -> Result<i32, Failure> {
    // What is not UTF-8 gets an answer too, rather than ending this.
    for line in reader.split(b'\n') {
        let line = line?;
        if let Some(resp) = handle_line(base_args, &String::from_utf8_lossy(&line)) {
            writeln!(writer, "{resp}")?;
            writer.flush()?;
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_initialize_and_tools_list() {
        let a = Args::default();
        let init = handle_line(
            &a,
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
        )
        .unwrap();
        assert!(init.contains(PROTOCOL_VERSION));
        assert!(init.contains("\"grasp\""));
        let list = handle_line(&a, r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#).unwrap();
        assert!(list.contains("grasp_spec"));
        assert!(list.contains("grasp_check"));
        assert!(list.contains("grasp_test"));
        assert!(list.contains("grasp_explain"));
        assert!(list.contains("compact") && list.contains("budget"));
        let invalid = handle_line(
            &a,
            r#"{"id":3,"method":"tools/call","params":{"name":"grasp_spec","arguments":{"budget":0.5}}}"#,
        ).unwrap();
        assert!(invalid.contains("-32602"));
        for (tool, args, says) in [
            ("grasp_spec", r#"{"file": "a.py"}"#, "not `file`"),
            (
                "grasp_check",
                r#"{"errors_only": "true"}"#,
                "takes a boolean",
            ),
            ("grasp_spec", r#"{"path": 3}"#, "takes a string"),
            ("grasp_explain", "[]", "not an object"),
            ("grasp_fix", "{}", "unknown tool"),
        ] {
            let params = format!(r#"{{"name":"{tool}","arguments":{args}}}"#);
            let call = format!(r#"{{"id":4,"method":"tools/call","params":{params}}}"#);
            let answer = handle_line(&a, &call).unwrap();
            assert!(
                answer.contains("-32602") && answer.contains(says),
                "{answer}"
            );
        }
        for bad in ["[]", "3", "{\"id\": 1"] {
            let answer = handle_line(&a, bad).unwrap();
            assert!(answer.contains("\"id\":null"), "{answer}");
        }
        let big = r#"{"id": 9007199254740993, "method": "ping"}"#;
        assert!(handle_line(&a, big).unwrap().contains("9007199254740993"));
        assert!(
            handle_line(
                &a,
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
            )
            .is_none()
        );
    }
}
