//! GCC diagnostics, JSON and SARIF 2.1.0 output formatting for `grasp check`.

use crate::check::{Finding, Outcome};
use crate::cli::Failure;
use crate::json::Json;
use std::io::Write;

/// What a check concluded, beyond the rules' own outcome.
pub struct Verdict {
    pub new: Vec<Finding>,
    pub accepted: usize,
    pub fixed: i64,
    pub vacuous: Vec<String>,
    /// Rules about change, which cannot run without `--base`.
    pub differential: Vec<String>,
    pub missing_externals: Vec<String>,
    pub warnings: Vec<String>,
    pub code: i32,
}

fn row(res: &Outcome, f: &Finding) -> Json {
    let m = res.meta(&f.rule);
    Json::obj([
        ("rule", Json::from(&f.rule)),
        ("severity", Json::from(&m.severity)),
        ("title", Json::from(&m.title)),
        ("why", Json::from(&m.why)),
        ("fix", Json::from(&m.fix)),
        ("subject", Json::from(&f.subject)),
        ("path", Json::from(&f.path)),
        ("line", Json::Int(f.line)),
        ("old", Json::Bool(f.old)),
        ("snippet", Json::from(&f.snippet)),
    ])
}

pub fn errors<'a>(res: &Outcome, new: &'a [Finding]) -> Vec<&'a Finding> {
    new.iter()
        .filter(|f| res.meta(&f.rule).severity == "error")
        .collect()
}

pub fn blocking(res: &Outcome, block_all: bool) -> Vec<&Finding> {
    res.unknowns
        .iter()
        .filter(|f| block_all || res.meta(&f.rule).on_unknown == "block")
        .collect()
}

fn timings(res: &Outcome) -> Json {
    let mut t: Vec<(String, Json)> = res
        .timings
        .iter()
        .map(|&(k, v)| (k.to_string(), Json::Float(v)))
        .collect();
    t.push(("n_facts".into(), Json::Int(res.n_facts as i64)));
    t.push(("n_parsed".into(), Json::Int(res.n_parsed as i64)));
    Json::Obj(t)
}

/// What is reported of `v`: without the warnings if only errors were asked for.
fn reported<'a>(res: &Outcome, v: &'a Verdict, errors_only: bool) -> Vec<&'a Finding> {
    match errors_only {
        true => errors(res, &v.new),
        false => v.new.iter().collect(),
    }
}

pub fn write_json(
    out: &mut dyn Write,
    res: &Outcome,
    v: &Verdict,
    errors_only: bool,
) -> Result<(), Failure> {
    let strs = |xs: &[String]| Json::Arr(xs.iter().map(Json::from).collect());
    let new = reported(res, v, errors_only);
    let doc = Json::obj([
        ("exit", Json::Int(v.code as i64)),
        (
            "new",
            Json::Arr(new.into_iter().map(|f| row(res, f)).collect()),
        ),
        ("accepted", Json::Int(v.accepted as i64)),
        ("fixed", Json::Int(v.fixed)),
        (
            "unknown",
            Json::Arr(res.unknowns.iter().map(|f| row(res, f)).collect()),
        ),
        ("vacuous", strs(&v.vacuous)),
        ("not_run", strs(&v.differential)),
        ("parse_errors", strs(&res.parse_errors)),
        ("missing_externals", strs(&v.missing_externals)),
        ("warnings", strs(&v.warnings)),
        (
            "scope",
            Json::Obj(
                res.scope
                    .iter()
                    .map(|(k, &v)| (k.clone(), Json::Int(v as i64)))
                    .collect(),
            ),
        ),
        ("timings", timings(res)),
    ]);
    write!(out, "{}", doc.dump())?;
    Ok(())
}

fn sarif_level(severity: &str) -> &'static str {
    match severity {
        "error" => "error",
        "warn" | "warning" => "warning",
        _ => "note",
    }
}

/// A path as a URI, in which few characters stand for themselves.
fn sarif_uri(path: &str) -> String {
    let mut out = String::new();
    for b in path.strip_prefix("./").unwrap_or(path).bytes() {
        match b {
            b if b.is_ascii_alphanumeric() || b"/._-~".contains(&b) => out.push(b.into()),
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn sarif_result(f: &Finding, level: &str, msg: String) -> Json {
    let uri = sarif_uri(&f.path);
    let line = f.line.max(1);
    Json::obj([
        ("ruleId", Json::from(&f.rule)),
        ("level", Json::Str(level.into())),
        ("message", Json::obj([("text", Json::Str(msg))])),
        (
            "locations",
            Json::Arr(vec![Json::obj([(
                "physicalLocation",
                Json::obj([
                    ("artifactLocation", Json::obj([("uri", Json::Str(uri))])),
                    (
                        "region",
                        Json::obj([
                            ("startLine", Json::Int(line)),
                            ("snippet", Json::obj([("text", Json::from(&f.snippet))])),
                        ]),
                    ),
                ]),
            )])]),
        ),
    ])
}

/// What kept the check from being complete: without it, no results would look like a pass.
fn sarif_run(res: &Outcome, v: &Verdict) -> Json {
    let mut notes = vec![];
    for (level, says, about) in [
        ("error", "cannot parse", &res.parse_errors),
        (
            "error",
            "nothing in this codebase is checked by",
            &v.vacuous,
        ),
        ("error", "no current facts for", &v.missing_externals),
        ("warning", "facts passed over:", &v.warnings),
    ] {
        notes.extend(about.iter().map(|x| {
            let text = Json::Str(format!("{says} {x}"));
            Json::obj([
                ("level", Json::Str(level.into())),
                ("message", Json::obj([("text", text)])),
            ])
        }));
    }
    let complete =
        v.vacuous.is_empty() && res.parse_errors.is_empty() && v.missing_externals.is_empty();
    Json::Arr(vec![Json::obj([
        ("executionSuccessful", Json::Bool(complete)),
        ("exitCode", Json::Int(v.code.into())),
        ("toolExecutionNotifications", Json::Arr(notes)),
    ])])
}

/// Emit SARIF 2.1.0 for GitHub Code Scanning and editor integrations.
pub fn write_sarif(
    out: &mut dyn Write,
    res: &Outcome,
    v: &Verdict,
    errors_only: bool,
    block_all: bool,
) -> Result<(), Failure> {
    let rules: Vec<Json> = res
        .meta
        .iter()
        .map(|(id, m)| {
            Json::obj([
                ("id", Json::from(id)),
                (
                    "shortDescription",
                    Json::obj([("text", Json::from(&m.title))]),
                ),
                ("fullDescription", Json::obj([("text", Json::from(&m.why))])),
                ("help", Json::obj([("text", Json::from(&m.fix))])),
                (
                    "defaultConfiguration",
                    Json::obj([("level", Json::Str(sarif_level(&m.severity).into()))]),
                ),
            ])
        })
        .collect();
    let mut results = Vec::with_capacity(v.new.len() + res.unknowns.len());
    for f in reported(res, v, errors_only) {
        let m = res.meta(&f.rule);
        let old = if f.old { ", in the base revision" } else { "" };
        let msg = format!("{} ({}{old})\nFix: {}", m.title, f.subject, m.fix);
        results.push(sarif_result(f, sarif_level(&m.severity), msg));
    }
    for f in &res.unknowns {
        let msg = format!("Could not decide rule `{}` for {}", f.rule, f.subject);
        let blocks = block_all || res.meta(&f.rule).on_unknown == "block";
        if blocks || !errors_only {
            let level = if blocks { "error" } else { "note" };
            results.push(sarif_result(f, level, msg));
        }
    }
    let doc = Json::obj([
        ("version", Json::Str("2.1.0".into())),
        (
            "$schema",
            Json::Str("https://json.schemastore.org/sarif-2.1.0.json".into()),
        ),
        (
            "runs",
            Json::Arr(vec![Json::obj([
                (
                    "tool",
                    Json::obj([(
                        "driver",
                        Json::obj([
                            ("name", Json::Str("grasp".into())),
                            ("version", Json::Str(env!("CARGO_PKG_VERSION").into())),
                            (
                                "informationUri",
                                Json::Str("https://github.com/GidiGumDrop/grasp".into()),
                            ),
                            ("rules", Json::Arr(rules)),
                        ]),
                    )]),
                ),
                ("invocations", sarif_run(res, v)),
                ("results", Json::Arr(results)),
            ])]),
        ),
    ]);
    writeln!(out, "{}", doc.dump())?;
    Ok(())
}

/// Keep each diagnostic on one line even when a title, fix or path contains controls.
fn clean(value: &str) -> String {
    value.replace(char::is_control, " ")
}

/// File and line are known. Omit the column rather than inventing precision.
pub fn write_gcc(
    out: &mut dyn Write,
    res: &Outcome,
    v: &Verdict,
    errors_only: bool,
    block_all: bool,
) -> Result<(), Failure> {
    for (findings, unknown) in [(&v.new, false), (&res.unknowns, true)] {
        for f in findings {
            let m = res.meta(&f.rule);
            let error = if unknown {
                block_all || m.on_unknown == "block"
            } else {
                m.severity == "error"
            };
            if errors_only && !error {
                continue;
            }
            let level = if error { "error" } else { "warning" };
            let status = if unknown { "undecided: " } else { "" };
            let old = if f.old { " (base revision)" } else { "" };
            let message = format!("[{}] {status}{}{} — {}", f.rule, m.title, old, m.fix);
            writeln!(
                out,
                "{}:{}: {level}: {}",
                clean(&f.path),
                f.line.max(1),
                clean(&message)
            )?;
        }
    }
    for (label, messages) in [
        ("error: cannot parse", &res.parse_errors),
        ("error: empty scope for", &v.vacuous),
        ("error: missing external facts for", &v.missing_externals),
        ("warning:", &v.warnings),
    ] {
        if !errors_only || label.starts_with("error") {
            for message in messages {
                writeln!(out, "grasp: {label} {}", clean(message))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::sarif_uri;

    #[test]
    fn a_path_is_escaped_in_a_uri() {
        assert_eq!(sarif_uri("./a/b.py"), "a/b.py");
        assert_eq!(sarif_uri("a b/%c#é?.py"), "a%20b/%25c%23%C3%A9%3F.py");
    }
}
