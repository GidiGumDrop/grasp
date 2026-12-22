//! What modules, packages and the calls between them are named, whatever way they are written.

mod common;

use common::link_all;
use std::collections::BTreeSet;

fn having(facts: &BTreeSet<String>, start: &str) -> Vec<String> {
    let all = facts.iter().filter(|f| f.starts_with(start));
    all.cloned().collect()
}

/// The targets of the calls in `path`.
fn targets(facts: &BTreeSet<String>, path: &str) -> Vec<String> {
    let at = format!("target(at(\"{path}\",");
    let all = having(facts, &at).into_iter();
    let last = all.filter_map(|f| Some(f.rsplit_once(",\"")?.1.trim_end_matches("\")").into()));
    let mut out: Vec<String> = last.collect();
    out.sort();
    out
}

#[test]
fn each_file_of_a_go_package_has_its_own_imports() {
    let facts = link_all(&[
        ("go.mod", "module example.com/app\n"),
        (
            "run/a.go",
            "package run\n\nimport \"os/exec\"\n\nfunc A() { exec.Command(\"a\"); help() }\n",
        ),
        (
            "run/b.go",
            "package run\n\nimport (\n\t\"os\"\n\texec \"example.com/app/fake\"\n)\n\n\
             func B() { os.Getenv(\"B\"); exec.Command(\"b\") }\n\nfunc help() {}\n",
        ),
        ("run/c.go", "package run\n\nfunc C() { help(); A() }\n"),
        ("fake/f.go", "package fake\n\nfunc Command(s string) {}\n"),
    ]);
    assert_eq!(
        targets(&facts, "run/a.go"),
        ["example.com/app/run.help", "os/exec.Command"]
    );
    assert_eq!(
        targets(&facts, "run/b.go"),
        ["example.com/app/fake.Command", "os.Getenv"]
    );
    assert_eq!(
        targets(&facts, "run/c.go"),
        ["example.com/app/run.A", "example.com/app/run.help"]
    );
}

#[test]
fn node_builtins_have_one_name() {
    let run = "export function f() { cp.execSync(\"ls\"); }\n";
    for import in [
        "import cp from \"child_process\";\n",
        "import * as cp from \"node:child_process\";\n",
        "import cp from \"node:child_process\";\n",
    ] {
        let facts = link_all(&[("a.ts", &format!("{import}{run}"))]);
        assert_eq!(
            targets(&facts, "a.ts"),
            ["child_process.execSync"],
            "{import}"
        );
    }
}

#[test]
fn python_modules_are_named_from_their_project() {
    let main = "from app.db import save\n\ndef main():\n    save()\n";
    let facts = link_all(&[
        ("backend/pyproject.toml", "[project]\nname = \"x\"\n"),
        ("backend/app/__init__.py", ""),
        ("backend/app/db.py", "def save(): ...\n"),
        ("backend/app/main.py", main),
    ]);
    assert_eq!(targets(&facts, "backend/app/main.py"), ["app.db.save"]);
    assert_eq!(having(&facts, "module(\"app.db\"").len(), 1);
}

#[test]
fn a_package_is_what_its_manager_calls_it() {
    let packages = |path: &str, text: &str| -> Vec<String> {
        let facts = link_all(&[("go.mod", "module example.com/app\n"), (path, text)]);
        let of = having(&facts, "imports_package(").into_iter();
        of.filter_map(|f| Some(f.split('"').nth(3)?.to_string()))
            .collect()
    };
    assert_eq!(
        packages("a.py", "import requests.adapters\nfrom . import b\n"),
        ["requests"]
    );
    let ts =
        "import get from \"lodash/get\";\nimport { x } from \"@a/b/c\";\nimport \"./own.css\";\n";
    assert_eq!(packages("web/a.ts", ts), ["@a/b", "lodash"]);
    let go = "package a\n\nimport (\n\t\"os/exec\"\n\t\"example.com/app/own\"\n)\n";
    assert!(packages("a.go", go).contains(&"os/exec".to_string()));
    let rust = "use std::process::Command;\nuse serde::de::Error;\n";
    assert_eq!(packages("src/a.rs", rust), ["serde", "std.process"]);
}
