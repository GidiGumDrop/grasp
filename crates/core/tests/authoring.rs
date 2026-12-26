//! Writing rules: `grasp rule new`, `grasp query` and `grasp explain --trace`.

mod common;

use common::{TmpDir, run_git, run_grasp};
use grasp_core::cli::{self, Failure};
use grasp_core::options::{self, Args};
use grasp_core::{author, query};
use std::io::Cursor;
use std::path::Path;

/// What a command says here, or why it does not.
fn say(t: &TmpDir, args: &[&str], input: Option<&str>) -> Result<String, String> {
    let mut argv: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    argv.push(t.path().display().to_string());
    let why = |f| match f {
        Failure::Usage(e) | Failure::Rules(e) | Failure::Other(e) => e,
        _ => "another failure".into(),
    };
    let a: Args = options::parse(&argv).map_err(why)?;
    let mut out = vec![];
    let mut input = input.map(Cursor::new);
    let done = match (a.cmd.as_str(), &mut input) {
        ("rule", Some(input)) => author::run(&a, Some(input), &mut out),
        ("query", Some(input)) => query::converse(&a, input, false, &mut out),
        _ => cli::run(&a, &mut out, None),
    };
    let text = String::from_utf8(out).unwrap();
    match done {
        Ok(0) => Ok(text),
        Ok(code) => Err(format!("{code}: {text}")),
        Err(f) => Err(format!("{text}{}", why(f))),
    }
}

fn project(files: &[(&str, &str)]) -> TmpDir {
    let t = TmpDir::new("authoring");
    t.write(".grasp/own.lp", "% Nothing yet.\n");
    for (path, text) in files {
        t.write(path, text);
    }
    t
}

const SHELL: &str = "import os\n\n\ndef run(x):\n    os.system(x)\n";
const WEB: &str = "\
import os
import requests
from app.base import Repository

os.system(\"top\")


class Users(Repository):
    def go(self):
        os.system(\"ls\")


class UserRepository(Repository): ...


class Deep(UserRepository): ...
";
const ROUTES: &str = "\
from app.auth import login


@login
def a(): ...


def b(): ...


def _c(): ...
";

fn python() -> TmpDir {
    project(&[
        ("app/shell.py", SHELL),
        ("app/web.py", WEB),
        ("app/base.py", "class Repository: ...\n"),
        ("app/auth.py", "def login(f): return f\n"),
        ("app/api/routes.py", ROUTES),
    ])
}

fn typescript() -> TmpDir {
    project(&[
        (
            "src/db/client.ts",
            "export function q() {}\nexport class Base {}\n",
        ),
        (
            "src/a.ts",
            "import { q, Base } from \"./db/client\";\nimport { redirect } from \"next/navigation\";\n\
             export function f() { q(); console.log(1); redirect(); }\n\
             export class A extends Base {}\nexport class BService extends Base {}\n",
        ),
    ])
}

fn rust() -> TmpDir {
    project(&[
        ("Cargo.toml", "[package]\nname = \"a-b\"\n"),
        (
            "src/lib.rs",
            "pub mod x;\nuse serde_json::Value;\npub trait Shape {}\npub struct Sq;\n\
             impl Shape for Sq {}\npub struct BigShape;\nimpl Shape for BigShape {}\n\
             #[must_use]\npub fn u() {}\npub fn v() {\n    println!();\n\
             \x20   std::process::Command::new(\"a\");\n}\n\
             mod inner {\n    fn w() {\n        println!();\n    }\n}\n",
        ),
        ("src/x.rs", "pub fn g() {\n    println!();\n}\n"),
    ])
}

fn go() -> TmpDir {
    project(&[
        ("go.mod", "module example.com/app\n"),
        (
            "db/db.go",
            "package db\n\nimport \"os/exec\"\n\nfunc Get() { exec.Command(\"a\") }\n\n\
             type UserStore struct{}\n\ntype Thing struct{}\n",
        ),
    ])
}

/// Write a rule with these options, and expect it to find something on these lines.
fn new_rule(t: &TmpDir, id: &str, options: &str, found: &[&str]) {
    let mut args = vec!["rule", "new", "--why", "It costs $5.", "--id", id];
    args.extend(options.split(' '));
    let said = say(t, &args, None).unwrap_or_else(|e| panic!("{options}: {e}"));
    let places: Vec<&str> = said
        .lines()
        .filter_map(|l| l.strip_prefix("  ")?.split_once("  "))
        .map(|(place, _)| place)
        .collect();
    assert_eq!(places, found, "{options}\n{said}");
    for case in ["good", "bad"] {
        let dir = format!(".grasp/fixtures/{id}/{case}-example");
        assert!(t.path().join(dir).is_dir(), "{options}");
    }
    let text = std::fs::read_to_string(t.path().join(format!(".grasp/{id}.lp"))).unwrap();
    assert!(text.contains("\"It costs $5.\""), "{text}");
}

/// All rules agree with their examples, and look at something.
fn holds(t: &TmpDir) {
    say(t, &["test"], None).expect("the examples agree");
    let root = t.path().to_str().unwrap();
    let out = run_grasp(&["check", "--no-server", "--no-cache", root]);
    assert_eq!(out.status.code(), Some(1), "violations, not invalid rules");
}

#[test]
fn templates_make_rules_for_python() {
    let t = python();
    let call = "--template restricted-call --target os.system --allow app.shell";
    new_rule(&t, "shell", call, &["app/web.py:5", "app/web.py:10"]);
    let import = "--template restricted-import --target app.auth --target requests";
    new_rule(&t, "auth", import, &["app/api/routes.py:1", "app/web.py:2"]);
    let names =
        "--template naming --kind class --inherits app.base.Repository --ends-with Repository";
    new_rule(&t, "names", names, &["app/web.py:8", "app/web.py:16"]);
    let login =
        "--template required-decorator --target app.auth.login --kind function --within app.api";
    new_rule(&t, "login", login, &["app/api/routes.py:8"]);
    holds(&t);
}

#[test]
fn templates_make_rules_for_typescript() {
    let t = typescript();
    let on = "--template restricted-call --target";
    new_rule(&t, "log", &format!("{on} console.log"), &["src/a.ts:3"]);
    new_rule(&t, "q", &format!("{on} src/db/client.q"), &["src/a.ts:3"]);
    let import = "--template restricted-import --target src/db/client";
    new_rule(&t, "db", import, &["src/a.ts:1"]);
    let import = "--template restricted-import --target next";
    new_rule(&t, "next", import, &["src/a.ts:2"]);
    // Facts have `node:fs` and `fs` by one name.
    new_rule(&t, "fs", &format!("{on} node:fs.rmSync"), &[]);
    new_rule(
        &t,
        "files",
        "--template restricted-import --target node:fs",
        &[],
    );
    let names = "--template naming --kind class --inherits src/db/client.Base --ends-with service";
    new_rule(&t, "names", names, &["src/a.ts:4"]);
    holds(&t);
}

#[test]
fn templates_make_rules_for_rust() {
    let t = rust();
    // A module written inside another is not a second finding.
    let print = "--template restricted-call --target println! --allow a_b::x";
    new_rule(&t, "print", print, &["src/lib.rs:11", "src/lib.rs:16"]);
    let command = "--template restricted-call --target std::process::Command::new";
    new_rule(&t, "command", command, &["src/lib.rs:12"]);
    // Code in the same crate cannot reach it by the crate's name.
    let own = "--template restricted-call --target a_b::x::made --within a_b";
    new_rule(&t, "made", own, &[]);
    let json = "--template restricted-import --target serde_json";
    new_rule(&t, "json", json, &["src/lib.rs:2"]);
    let names = "--template naming --kind struct --inherits a_b::Shape --ends-with shape";
    new_rule(&t, "names", names, &["src/lib.rs:4"]);
    let must = "--template required-decorator --target must_use --kind function --within a_b.x";
    new_rule(&t, "must", must, &["src/x.rs:1"]);
    holds(&t);
}

#[test]
fn templates_make_rules_for_bash() {
    let run = "#!/bin/sh\n. lib/log.sh\nstart() {\n  sudo pacman -R x\n  say hi\n}\n";
    let t = project(&[("bin/run", run), ("lib/log.sh", "say() { :; }\n")]);
    let on = "--template restricted-call --target";
    new_rule(&t, "pacman", &format!("{on} pacman"), &["bin/run:4"]);
    new_rule(&t, "say", &format!("{on} lib/log.sh.say"), &["bin/run:5"]);
    let import = "--template restricted-import --target lib/log.sh --within bin";
    new_rule(&t, "log", import, &["bin/run:2"]);
    let names = "--template naming --kind function --ends-with service --within bin";
    new_rule(&t, "names", names, &["bin/run:3"]);
    holds(&t);
}

#[test]
fn templates_make_rules_for_go() {
    let t = go();
    let call = "--template restricted-call --target os/exec.Command";
    new_rule(&t, "exec", call, &["db/db.go:5"]);
    let import = "--template restricted-import --target os/exec --allow example.com/app/sh";
    new_rule(&t, "import", import, &["db/db.go:3"]);
    let names = "--template naming --kind struct --within example.com/app/db --ends-with store";
    new_rule(&t, "names", names, &["db/db.go:9"]);
    holds(&t);
}

/// The files of the rules, to see that nothing was added.
fn rule_files(dir: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(dir.join(".grasp")).unwrap();
    let mut names: Vec<String> = entries
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_rule_that_cannot_work_is_not_written() {
    let t = python();
    for (options, said) in [
        ("", "a new rule needs --template and --why"),
        ("--template naming --why w", "--kind and --ends-with"),
        (
            "--template naming --why w --kind class --ends-with x",
            "--within MODULE or --inherits NAME",
        ),
        (
            "--template naming --why w --kind class --ends-with x --within lib",
            "There is no module lib",
        ),
        (
            "--template restricted-call --why w --target a.b --allow app --within app.web",
            "nothing was written",
        ),
        (
            "--template restricted-call --why w --target a.b --kind class",
            "does not use --kind",
        ),
        (
            "--template required-decorator --why w --target a.b --kind struct --within app",
            "class, function and method",
        ),
    ] {
        let mut args = vec!["rule", "new"];
        args.extend(options.split_whitespace());
        let e = say(&t, &args, None).expect_err(options);
        assert!(e.contains(said), "{options}: {e}");
    }
    let args = "rule new --template restricted-call --why w --target os.system --id shell";
    let args: Vec<&str> = args.split(' ').collect();
    let shown = say(&t, &[&args[..], &["--dry-run"]].concat(), None).unwrap();
    assert!(shown.contains("--- fixtures/shell/bad-example/a_feature.py"));
    assert_eq!(rule_files(t.path()), ["own.lp"]);
    say(&t, &args, None).unwrap();
    let again = say(&t, &args, None).unwrap_err();
    assert!(again.contains("there is a rule shell already"), "{again}");
    // Without a terminal nobody is asked: a script hears what is missing.
    let out = run_grasp(&["rule", "new", t.path().to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("a new rule needs"));
}

#[test]
fn the_wizard_asks_for_what_is_missing() {
    let t = python();
    // A wrong answer is asked for again, and an empty one takes the default.
    let answers = "magic\n1\nos system\nos.system, builtins.eval\napp.shell\n\n\
                   One place to secure, and to log.\n\n\nfatal\nwarn\nshell\n";
    let cancelled = say(&t, &["rule", "new"], Some(&format!("{answers}no\n"))).unwrap();
    assert!(cancelled.contains("Nothing was written"), "{cancelled}");
    let stopped = say(&t, &["rule", "new"], Some("1\n")).unwrap_err();
    assert!(stopped.contains("stopped: nothing was written"));
    assert_eq!(rule_files(t.path()), ["own.lp"]);

    let said = say(&t, &["rule", "new"], Some(&format!("{answers}\n"))).unwrap();
    for part in [
        "--template takes one of",
        "--target takes a name, not `os system`",
        "--severity takes one of error and warn",
        "--- fixtures/shell/good-example/app/shell.py",
        "there is no call of builtins.eval",
        "It finds 2 places",
    ] {
        assert!(said.contains(part), "{part}\n{said}");
    }
    let text = std::fs::read_to_string(t.path().join(".grasp/shell.lp")).unwrap();
    assert!(text.contains("rule(\"shell\", warn)."));
    assert!(text.contains("\"One place to secure, and to log.\""));
    say(&t, &["test"], None).expect("the examples agree");
    // An answer is checked against those before it, and one of these two is needed.
    let answers = "3\nstruct\nclass\nRepository\n\n\napp.web\n\nw\n\n\n\n\n\n";
    let said = say(&t, &["rule", "new"], Some(answers)).unwrap();
    assert!(said.contains("not `struct`") && said.contains("takes one line of text"));
    let options = "rule new --template naming --kind class --within app.web --ends-with x";
    // What an option says is not asked for.
    let options: Vec<&str> = options.split(' ').collect();
    let said = say(&t, &options, Some("\n\nw\n\n\n\n\n\n")).unwrap();
    let wrong = options[..6].join(" ").replace("class", "struct");
    let wrong: Vec<&str> = wrong.split(' ').collect();
    let e = say(&t, &wrong, Some("x\n")).unwrap_err();
    assert!(e.contains("not `struct`"), "{e}");
    assert!(!said.contains("Which word") && said.contains("Which modules does it leave out?"));
}

#[test]
fn typescript_has_no_decorators_to_ask_for() {
    let t = typescript();
    let said = say(&t, &["rule", "new"], Some("required-decorator\n")).unwrap_err();
    assert!(
        said.contains("grasp sees no decorators in TypeScript"),
        "{said}"
    );
}

#[test]
fn a_question_is_answered_from_the_code() {
    let t = python();
    let ask = |q: &str, more: &[&str]| say(&t, &[&["query", q][..], more].concat(), None);
    let said = ask("call(At, F, _, \"system\"), def(F, K, _, _).", &[]).unwrap();
    assert_eq!(
        said,
        "At              F                   K\n\
         app/shell.py:5  \"app.shell.run\"     function\n\
         app/web.py:10   \"app.web.Users.go\"  method\n\
         2 answers\n"
    );
    let one = ask("target(At, \"os.system\")", &["--limit", "1"]).unwrap();
    assert!(one.contains("3 answers, 1 shown"), "{one}");
    let here = ask("target(At, \"os.system\")", &["--path", "app/shell.py"]).unwrap();
    assert!(here.contains("1 answer\n"), "{here}");
    assert_eq!(ask("module(_, _, python)", &[]).unwrap(), "Yes\n");
    let wide = ask("lines(M, N), N > 10, private(_X)", &[]).unwrap_err();
    assert!(wide.contains("cross product"), "{wide}");
    let json = ask("private(N), named(S, N)", &["--json"]).unwrap();
    assert!(
        json.contains("\"S\": \"\\\"app.api.routes._c\\\"\""),
        "{json}"
    );

    // Where a question stops matching.
    let none = ask("def(F, function, M, _), lines(M, N), N > 100", &[]).unwrap();
    let steps: Vec<&str> = none.lines().collect();
    assert_eq!(steps[0], "Nothing matches");
    assert!(steps[1].ends_with("5 matches") && steps[3].ends_with("nothing"));

    for (question, why) in [
        ("def(X)", "schema has def/4"),
        ("p(X). q(X) :- r(X)", "one thing at a time"),
        ("was(def(F, _, _, _))", "--base REV"),
        ("not private(N)", "not bound"),
        ("def(", "cannot be asked"),
    ] {
        let e = ask(question, &[]).unwrap_err();
        assert!(e.contains(why), "{question}: {e}");
    }
}

#[test]
fn questions_can_build_on_rules_facts_and_each_other() {
    let t = python();
    t.write(
        ".grasp/own.lp",
        "external(\"owner\", 2). mine(M) :- owner(M, \"me\"). short(M) :- lines(M, N), N < 3.\n",
    );
    t.write(
        "facts.jsonl",
        "{\"fact\": \"owner\", \"args\": [\"app.web\", \"me\"]}\n",
    );
    let asked = "% long ones\nbig(M) :- lines(M, N), N > 8.\n\nbig(M), not short(M)\nfacts lines\nquit\nbad(\n";
    let said = say(&t, &["query"], Some(asked)).unwrap();
    assert!(
        said.contains("\"app.web\"") && said.contains("2 answers"),
        "{said}"
    );
    assert!(said.contains("lines(M, N)\n    a file of module M"));
    let wrong = say(&t, &["query"], Some("big(M)\n")).unwrap_err();
    assert!(wrong.contains("nothing defines big/1"), "{wrong}");

    let missing = say(&t, &["query", "mine(M)"], None).unwrap();
    assert!(
        missing.contains("Incomplete: nothing gives owner"),
        "{missing}"
    );
    let facts = t.path().join("facts.jsonl");
    let facts = ["query", "mine(M)", "--facts", facts.to_str().unwrap()];
    let given = say(&t, &facts, None).unwrap();
    assert!(given.ends_with("\"app.web\"\n1 answer\n"), "{given}");

    run_git(t.path(), &["init", "-q", "-b", "main"]);
    run_git(t.path(), &["add", "-A"]);
    run_git(t.path(), &["commit", "-qm", "Start"]);
    t.write("app/shell.py", "");
    let gone = [
        "query",
        "was(def(F,_,_,_)), not def(F,_,_,_)",
        "--base",
        "HEAD",
    ];
    let gone = say(&t, &gone, None).unwrap();
    assert!(gone.contains("\"app.shell.run\"\n1 answer"), "{gone}");
}

/// Rules with recursion, an aggregate, arithmetic and alternatives in them.
const RULES: &str = "\
rule(\"heirs\", error). title(\"heirs\", \"t\"). why(\"heirs\", \"w\"). fix(\"heirs\", \"f\"). applies(\"heirs\", \"*\").
heir(C) :- heir(B), base(C, B).
heir(C) :- base(C, \"app.base.Repository\").
size(C, N+1) :- def(C, class, _, _), N = #count{ F : member(F, C) }.
scope(\"heirs\", C) :- heir(C).
violation(\"heirs\", C, At) :-
    heir(C), not def(C, (function;method), _, _), size(C, N), N < 2, def(C, _, _, At).
rule(\"gone\", error). title(\"gone\", \"t\"). why(\"gone\", \"w\"). fix(\"gone\", \"f\"). applies(\"gone\", \"*\").
scope(\"gone\", F) :- was(def(F, _, _, _)).
violation(\"gone\", F, was(At)) :- was(def(F, _, _, At)), not def(F, _, _, _).
";

#[test]
fn a_finding_is_traced_to_its_facts() {
    let t = python();
    t.write(".grasp/own.lp", RULES);
    let said = say(&t, &["explain", "heirs", "--trace"], None).unwrap();
    let second = said.split("\n\n").nth(1).unwrap();
    // What a conclusion follows from is below it, in the fewest steps there are.
    let base = |c: &str, b: &str| format!("base(\"app.web.{c}\",\"app.{b}\")  [in the code]");
    let deep = base("Deep", "web.UserRepository");
    let direct = base("UserRepository", "base.Repository");
    for line in [
        "app/web.py:16  class Deep(UserRepository): ...",
        "  violation(\"heirs\",\"app.web.Deep\",at(\"app/web.py\",16,0))  [own.lp:6]",
        "    heir(\"app.web.Deep\")  [own.lp:2]",
        "      heir(\"app.web.UserRepository\")  [own.lp:3]",
        &format!("        {direct}"),
        &format!("      {deep}"),
        "    not def(\"app.web.Deep\",function,_,_)  [there is none]",
        "    size(\"app.web.Deep\",1)  [own.lp:4]",
        "      #count{ F : member(F,\"app.web.Deep\") } = 0  [it is 0]",
        "    1 < 2  [holds]",
    ] {
        assert!(second.lines().any(|l| l == line), "{line}\n{second}");
    }
    let limited = say(&t, &["explain", "heirs", "--trace", "--limit", "1"], None).unwrap();
    assert!(limited.contains("2 findings, 1 shown"), "{limited}");
    let away = ["explain", "heirs", "--trace", "--path", "app/shell.py"];
    let away = say(&t, &away, None).unwrap();
    assert_eq!(away, "It finds nothing in that file\n");

    for (args, why) in [
        (&["explain", "--trace"][..], "which rule?"),
        (&["explain", "nope", "--trace"], "there is no rule `nope`"),
        (&["explain", "gone", "--trace"], "--base REV"),
    ] {
        let e = say(&t, args, None).unwrap_err();
        assert!(e.contains(why), "{args:?}: {e}");
    }
    run_git(t.path(), &["init", "-q", "-b", "main"]);
    run_git(t.path(), &["add", "-A"]);
    run_git(t.path(), &["commit", "-qm", "Start"]);
    t.write("app/shell.py", "");
    let gone = ["explain", "gone", "--trace", "--base", "HEAD"];
    let gone = say(&t, &gone, None).unwrap();
    assert!(gone.starts_with("app/shell.py:4  def run(x):\n"), "{gone}");
    let was = "was(def(\"app.shell.run\",function,\"app.shell\",at(\"app/shell.py\",4,0)))";
    assert!(gone.contains(was), "{gone}");
}

#[test]
fn a_rule_without_findings_shows_where_it_stops() {
    let t = python();
    t.write(".grasp/own.lp", RULES);
    t.write("app/web.py", "class Users: ...\n");
    let said = say(&t, &["explain", "heirs", "--trace"], None).unwrap();
    assert!(said.starts_with("It finds nothing\n\nown.lp:6\n"), "{said}");
    let first = said.lines().nth(3).unwrap();
    assert!(first.starts_with("  heir(C)") && first.ends_with("nothing"));
}
