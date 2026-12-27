//! Commands as people and scripts give them: where they are run, options they do not have, files
//! that cannot be read. Each of these once passed over something without a word.

mod common;

use common::{TmpDir, grasp_bin, run_git};
use grasp_core::check::Session;
use grasp_core::rules;
use std::io::Write;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::{Command, Stdio};

const RULE: &str =
    "rule(\"no-eval\", error). title(\"no-eval\", \"No eval\"). why(\"no-eval\", \"w\").
fix(\"no-eval\", \"f\"). applies(\"no-eval\", \"src/*\").
scope(\"no-eval\", M) :- module(M, _, _).
";
const FINDS: &str = "violation(\"no-eval\", F, At) :- call(At, F, _, \"eval\").\n";

fn project(rules: &str) -> TmpDir {
    let t = TmpDir::new("commands");
    t.write(".grasp/r.lp", rules);
    t.write("src/a.py", "def f(x):\n    return eval(x)\n");
    t
}

/// The exit code of `grasp ARGS` run in `dir`, and all it printed.
fn say(dir: &Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(grasp_bin())
        .args(args)
        .current_dir(dir)
        .env("GRASP_NO_SERVER", "1")
        .env("GRASP_CACHE_DIR", dir.join(".cache"))
        .output()
        .unwrap();
    let text = [out.stdout, out.stderr].concat();
    let code = out.status.code().unwrap();
    (code, String::from_utf8_lossy(&text).into_owned())
}

fn expect(dir: &Path, args: &[&str], code: i32, says: &str) {
    let (got, text) = say(dir, args);
    assert_eq!(got, code, "{args:?}: {text}");
    assert!(text.contains(says), "{args:?}: {text}");
}

#[test]
fn a_command_inside_a_project_is_about_all_of_it() {
    let t = project(&format!("{RULE}{FINDS}"));
    let src = t.path().join("src");
    expect(&src, &["check"], 1, "  src/a.py:2  return eval(x)");
    expect(&src, &["spec", "--path", "a.py"], 0, "no-eval");
    let full = src.join("new.py");
    let full = full.to_str().unwrap();
    expect(t.path(), &["spec", "--path", full], 0, "no-eval");
    expect(
        t.path(),
        &["spec", "--path", "./src/../src/a.py"],
        0,
        "no-eval",
    );
    let call = ["query", "call(At, F, _, \"eval\")", "--path", "a.py"];
    expect(&src, &call, 0, "src/a.py:2");
    expect(t.path(), &["spec", "--path", "/etc/hosts"], 2, "is not in");
}

#[test]
fn what_a_command_would_pass_over_is_an_error() {
    let t = project(&format!("{RULE}{FINDS}"));
    for (args, says) in [
        (&["check", "src/a.py"][..], "takes a directory"),
        (&["check", "nope"], "there is no directory nope"),
        (&["check", "--trace"], "grasp check does not take --trace"),
        (&["check", "--base", "--json"], "--base needs a value"),
        (&["check", "--json=1"], "--json takes no value"),
        (&["check", "--base=--output=x"], "is no revision"),
        (
            &["check", "--baseline", "nope.lp"],
            "cannot read the baseline",
        ),
        (
            &["check", "--baseline", ".grasp"],
            "cannot read the baseline",
        ),
    ] {
        expect(t.path(), args, 2, says);
    }
    expect(
        t.path(),
        &["check", "--format=gcc"],
        1,
        "src/a.py:2: error: [no-eval]",
    );
}

#[test]
fn a_statement_about_no_rule_is_an_error() {
    let cases = [
        (
            "violation(\"no-evl\", F, At) :- call(At, F, _, \"eval\").",
            "violation is about \"no-evl\", which no rule(..) declares",
        ),
        ("rule(\"no-eval\", warn).", "has another severity at r.lp:1"),
        (
            "on_unknown(\"no-eval\", blok).",
            "takes block or report, not `blok`",
        ),
    ];
    for (more, says) in cases {
        let t = project(&format!("{RULE}{FINDS}{more}\n"));
        expect(t.path(), &["check"], 2, says);
    }
    // Which rule a finding is of can depend on the code.
    let made = "violation(N, F, At) :- call(At, F, _, N).\n";
    let t = project(&format!("{RULE}{made}"));
    expect(t.path(), &["check"], 1, "error[eval]: No rule(..) declares");
}

#[test]
fn files_that_cannot_be_read_are_not_passed_over() {
    let t = project(&format!("{RULE}{FINDS}"));
    let file = t.path().join("src/a.py");
    std::fs::set_permissions(&file, PermissionsExt::from_mode(0o000)).unwrap();
    // Root reads everything.
    if std::fs::read(&file).is_err() {
        expect(t.path(), &["check"], 2, "cannot read src/a.py");
    }
    std::fs::set_permissions(&file, PermissionsExt::from_mode(0o644)).unwrap();
    t.write("other.lp", &format!("{RULE}{FINDS}"));
    symlink("../other.lp", t.path().join(".grasp/more.lp")).unwrap();
    expect(t.path(), &["check"], 2, "more.lp is a symbolic link");
}

#[test]
fn rules_and_reports_from_windows_are_read() {
    let rules = format!("\u{feff}{RULE}{FINDS}").replace('\n', "\r\n");
    let t = project(&rules);
    expect(t.path(), &["check"], 1, "src/a.py:2");
    let clean = vec![r#"{"name": "a", "vulns": []}"#; 100].join(",");
    let report = format!("\u{feff}{{\"dependencies\": [{clean}]}}");
    t.write("report.json", &report);
    expect(
        t.path(),
        &["osv", "report.json"],
        0,
        "\"provides\": \"vuln\"",
    );
    t.write("report.json", "{\"message\": \"rate limited\"}");
    expect(t.path(), &["osv", "report.json"], 2, "this is no report");
}

#[test]
fn a_baseline_knows_lines_with_tabs_again() {
    let t = project(&format!("{RULE}{FINDS}"));
    t.write("src/b.py", "def g(x):\n\ty =\teval(x)  # \u{200b}\n");
    expect(t.path(), &["baseline"], 0, "2 findings");
    expect(t.path(), &["check"], 0, "2 known findings");
}

#[test]
fn findings_quote_the_line_they_are_on() {
    // What some editors take for the end of a line is none in any of these languages.
    for end in ["\x0c", "\x0b", "\x1c", "\u{85}", "\u{2028}"] {
        let t = project(&format!("{RULE}{FINDS}"));
        t.write("src/a.py", &format!("# one{end}more\ny = 1\nx = eval(y)\n"));
        let go = format!("package m\n// one{end}more\nfunc f() {{\n\teval(y)\n}}\n");
        t.write("src/a.go", &go);
        expect(t.path(), &["check"], 1, "src/a.py:3  x = eval(y)");
        expect(t.path(), &["check"], 1, "src/a.go:4  eval(y)");
    }
}

#[test]
fn links_are_the_same_in_git_as_on_disk() {
    let new = "violation(\"no-eval\", F, At) :- def(F, _, _, At), not was(def(F, _, _, _)).\n";
    let t = project(&format!("{RULE}{new}"));
    t.write("lib/z.py", "def z(): pass\n");
    for (to, at) in [
        ("../lib/z.py", "src/z.py"),
        ("z.py", "src/again.py"),
        ("nowhere.py", "src/none.py"),
        ("/etc/hostname", "src/out.py"),
    ] {
        symlink(to, t.path().join(at)).unwrap();
    }
    std::fs::remove_file(t.path().join("src/out.py")).unwrap();
    run_git(t.path(), &["init", "-q"]);
    // Before the first commit there is nothing to compare with.
    expect(
        t.path(),
        &["check", "--base", "HEAD"],
        0,
        "1 more rule with --base",
    );
    run_git(t.path(), &["add", "-A"]);
    run_git(t.path(), &["commit", "-qm", "Start"]);
    expect(t.path(), &["check", "--base", "HEAD"], 0, "Passed");
}

#[test]
fn a_report_names_paths_as_uris_and_says_what_was_not_checked() {
    let t = project(&format!("{RULE}{FINDS}"));
    t.write("src/a b#.py", "eval(1)\n");
    t.write("src/broken.py", "def (:\n");
    let (code, sarif) = say(t.path(), &["check", "--format", "sarif"]);
    assert_eq!(code, 2);
    for part in [
        "\"uri\": \"src/a%20b%23.py\"",
        "\"executionSuccessful\": false",
        "cannot parse src/broken.py",
    ] {
        assert!(sarif.contains(part), "{part}: {sarif}");
    }
}

#[test]
fn an_example_that_does_not_parse_shows_nothing() {
    let t = project(&format!("{RULE}{FINDS}"));
    t.write(".grasp/fixtures/no-eval/bad-a/a.py", "eval(1)\n");
    t.write(".grasp/fixtures/no-eval/good-a/a.py", "def (:\n");
    expect(
        t.path(),
        &["test"],
        1,
        "expected good, got one that does not parse",
    );
}

#[test]
fn a_session_keeps_its_findings_beside_a_file_that_does_not_parse() {
    let t = project(&format!("{RULE}{FINDS}"));
    t.write("src/broken.py", "def (:\n");
    let rules = rules::load(&t.path().join(".grasp")).unwrap();
    let mut session = Session::new(rules, t.path(), None).unwrap();
    for _ in 0..3 {
        let res = session.check(false).unwrap();
        assert_eq!((res.violations.len(), res.parse_errors.len()), (1, 1));
    }
}

#[test]
fn adding_a_pack_says_which_files_it_left() {
    let t = project(&format!("{RULE}{FINDS}"));
    t.write(".grasp/size.lp", "% mine\n");
    expect(
        t.path(),
        &["init", "--pack", "size"],
        0,
        "it is left as it is",
    );
}

#[test]
fn a_question_is_told_from_a_statement() {
    let t = project(&format!("{RULE}{FINDS}"));
    for text in [":-", "was("] {
        let ask = format!("call(At, F, _, _), F != {text:?}\n");
        let mut child = Command::new(grasp_bin())
            .arg("query")
            .current_dir(t.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(ask.as_bytes())
            .unwrap();
        let said = child.wait_with_output().unwrap().stdout;
        let said = String::from_utf8_lossy(&said);
        assert!(said.contains("src/a.py:2"), "{text}: {said}");
    }
    let earlier = ["query", "was(def(F, _, _, _))"];
    expect(t.path(), &earlier, 2, "say which with --base REV");
}

#[test]
fn a_long_way_to_a_finding_is_traced() {
    let next =
        "violation(\"no-eval\", F, At) :- reach(F, \"a.f99\"), def(F, _, _, At), F = \"a.f0\".
reach(F, G) :- calls(F, G).
reach(F, H) :- reach(F, G), calls(G, H).
calls(F, G) :- call(At, F, _, _), target(At, G).\n";
    let t = project(&format!("{RULE}{next}"));
    let def = |i: u32| format!("def f{i}(): return f{}()\n", i + 1);
    let all: String = (0..99).map(def).collect();
    t.write("src/a.py", &(all + "def f99(): pass\n"));
    let trace = ["explain", "no-eval", "--trace"];
    expect(t.path(), &trace, 0, "target(at(\"src/a.py\",1,1),\"a.f1\")");
}

#[test]
fn a_finding_without_a_place_says_so() {
    let mixed = "violation(\"no-eval\", At, F) :- call(At, F, _, \"eval\").\n";
    let t = project(&format!("{RULE}{mixed}"));
    let says = "nowhere: a violation(Id, Subject, At) ends with an at(..)";
    expect(t.path(), &["check"], 1, says);
}

#[test]
fn rules_are_made_though_nobody_reads_on() {
    let t = TmpDir::new("closed");
    let vendored = "app/[slug]/vendor/x.py";
    t.write(vendored, "def f(x):\n    return eval(x)\n");
    t.write("src/a.py", "def g(x):\n    return eval(x)\n");
    std::fs::create_dir(t.path().join(".grasp")).unwrap();
    let mut child = Command::new(grasp_bin())
        .args(["init", "--commits", "0"])
        .current_dir(t.path())
        .env("GRASP_CACHE_DIR", t.path().join(".cache"))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    assert!(child.wait().unwrap().success());
    // What is accepted is this code, not that of others, whatever their directory is called.
    let accepted = std::fs::read_to_string(t.path().join(".grasp/baseline.lp")).unwrap();
    assert!(
        accepted.contains("eval(x)") && accepted.contains("a.g"),
        "{accepted}"
    );
    assert!(!accepted.contains("x.f"), "{accepted}");
    expect(t.path(), &["check"], 0, "Passed");
}

#[test]
fn a_history_without_a_cache_leaves_none() {
    let t = project(&format!("{RULE}{FINDS}"));
    run_git(t.path(), &["init", "-q"]);
    for text in ["def f(x): pass\n", "def f(x):\n    return eval(x)\n"] {
        t.write("src/a.py", text);
        run_git(t.path(), &["add", "src"]);
        run_git(t.path(), &["commit", "-qm", "more"]);
    }
    let saved = t.path().join(".cache");
    expect(t.path(), &["history", "--no-cache"], 0, "return eval(x)");
    assert!(!saved.exists());
    expect(t.path(), &["history"], 0, "return eval(x)");
    assert!(saved.exists());
}

/// Calls and elements in places where some rules read more of them than others.
const PAGE: &str = "export function Page(ok: boolean) {
    render(ok ? <App /> : fallback(), x().y(), z());
    const x = <div a={foo().bar()} />;
    if ((<div /> || check()) === true) {
        throw ok ? <Err /> : makeErr(new A(b()));
    }
    return <span {...c()}>{bar()}<b on={() => d(<i />)} /></span>;
}
";

#[test]
fn what_did_not_change_is_not_new_whatever_the_rules_ask_of_one_revision() {
    let t = project("");
    t.write("src/page.tsx", PAGE);
    run_git(t.path(), &["init", "-q"]);
    run_git(t.path(), &["add", "-A"]);
    run_git(t.path(), &["commit", "-qm", "Start"]);
    for fact in ["call(At, F, C, N)", "element(At, F, S)"] {
        for asked in [
            "arg(At, _, str(\"none\")), call(At, F, _, _)",
            "flow(input(\"none\", _), _, _), def(F, _, _, At)",
            "compares(F, \"none\", _, At)",
            "raises(F, \"none\", At, _)",
            "element(At, F, \"none\")",
        ] {
            let rules = format!(
                "{RULE}violation(\"no-eval\", F, At) :- {fact}, not was({fact}).
violation(\"no-eval\", F, At) :- {asked}.\n"
            );
            t.write(".grasp/r.lp", &rules);
            expect(t.path(), &["check", "--base", "HEAD"], 0, "Passed");
        }
    }
}
