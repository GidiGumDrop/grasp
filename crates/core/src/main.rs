//! The grasp command. See `grasp_core::cli`.

use grasp_core::cli::{self, Failure};
use grasp_core::options::{self, Args};
use grasp_core::style::Style;
use grasp_core::{author, hook, query, serve};
use std::io::{IsTerminal, Write};

/// Whether a running server can answer this: it knows only the plain options.
fn quick(a: &Args) -> bool {
    matches!(a.cmd.as_str(), "check" | "spec")
        && !a.no_server
        && !a.no_cache
        && !matches!(a.format.as_deref(), Some("sarif" | "gcc"))
        && a.facts.is_empty()
        && a.scip.is_empty()
        && !a.verify_rules
        && a.rules_hash.is_none()
        && a.profile.is_none()
        && a.baseline_mode.is_none()
        && a.max_memory_mb.is_none()
        && std::env::var_os("GRASP_NO_SERVER").is_none()
}

/// Whether what goes to `stream` is read on a terminal that shows colours.
fn colours(stream: &impl IsTerminal) -> bool {
    stream.is_terminal()
        && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
        && std::env::var_os("TERM").is_none_or(|t| t != "dumb")
}

fn run(a: &Args) -> i32 {
    if let Some((code, out, err)) = quick(a).then(|| serve::ask(a)).flatten() {
        let _ = std::io::stdout().write_all(&out);
        let _ = std::io::stderr().write_all(&err);
        return code;
    }
    let mut out = std::io::stdout().lock();
    // Someone who can be asked: neither end is a pipe.
    let person = std::io::stdin().is_terminal() && out.is_terminal();
    let mut input = std::io::stdin().lock();
    let r = match a.cmd.as_str() {
        "serve" => serve::serve(a),
        "hook" => hook::run(a, &mut input, &mut out, &mut std::io::stderr()),
        "mcp" => grasp_core::mcp::run_stdio(a, input, &mut out),
        "query" => query::converse(a, &mut input, person, &mut out),
        "rule" if person => author::run(a, Some(&mut input), &mut out),
        _ => cli::run(a, &mut out, None),
    };
    r.unwrap_or_else(|f| serve::report(f, Style::of(a), &mut std::io::stderr()))
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let code = match options::parse(&argv) {
        Ok(mut a) => {
            if a.cmd == "check" && a.base.as_deref() == Some("auto") {
                a.base = hook::base(&a.root);
            }
            a.color.get_or_insert(colours(&std::io::stdout()));
            run(&a)
        }
        // Asked for, so it goes where a pager can have it.
        Err(f @ (Failure::Help(_) | Failure::Version)) => {
            let a = Args {
                color: Some(colours(&std::io::stdout())),
                ..Args::default()
            };
            serve::report(f, Style::of(&a), &mut std::io::stdout())
        }
        Err(f) => {
            let a = Args {
                color: Some(colours(&std::io::stderr())),
                ..Args::default()
            };
            serve::report(f, Style::of(&a), &mut std::io::stderr())
        }
    };
    let _ = std::io::stdout().flush();
    std::process::exit(code);
}
