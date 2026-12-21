//! The grasp command. See `grasp_core::cli`.

use grasp_core::cli;
use grasp_core::serve;
use std::io::Write;

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let code = match cli::parse(&argv) {
        Err(f) => serve::report(f, &mut std::io::stderr()),
        Ok(a) => {
            let quick = matches!(a.cmd.as_str(), "check" | "spec")
                && !a.no_server
                && a.format.as_deref() != Some("sarif")
                && a.facts.is_empty()
                && a.scip.is_empty()
                && !a.verify_rules
                && a.rules_hash.is_none()
                && a.profile.is_none()
                && a.baseline_mode.is_none()
                && a.max_memory_mb.is_none()
                && std::env::var_os("GRASP_NO_SERVER").is_none();
            match quick.then(|| serve::ask(&a)).flatten() {
                Some((code, out, err)) => {
                    let _ = std::io::stdout().write_all(&out);
                    let _ = std::io::stderr().write_all(&err);
                    code
                }
                None => {
                    let mut out = std::io::stdout().lock();
                    let r = if a.cmd == "serve" {
                        serve::serve(&a)
                    } else if a.cmd == "mcp" {
                        let stdin = std::io::stdin();
                        grasp_core::mcp::run_stdio(&a, stdin.lock(), &mut out)
                    } else {
                        cli::run(&a, &mut out, None)
                    };
                    match r {
                        Ok(code) => code,
                        Err(f) => serve::report(f, &mut std::io::stderr()),
                    }
                }
            }
        }
    };
    let _ = std::io::stdout().flush();
    std::process::exit(code);
}
