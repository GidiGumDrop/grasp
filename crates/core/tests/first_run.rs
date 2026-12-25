//! What a repository hears the first time grasp runs in it: nothing that is not so.

mod common;

use common::{TmpDir, grasp_bin};
use std::path::Path;
use std::process::{Command, Output};

fn run_grasp(dir: &Path, args: &[&str]) -> Output {
    Command::new(grasp_bin())
        .env("GRASP_CACHE_DIR", env!("CARGO_TARGET_TMPDIR"))
        .env("GRASP_NO_SERVER", "1")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("run grasp")
}

/// Runs `init` and gives what it said, then checks that its own examples pass.
fn init(t: &TmpDir) -> String {
    let out = run_grasp(t.path(), &["init"]);
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{said}");
    let test = run_grasp(t.path(), &["test"]);
    let tested = String::from_utf8_lossy(&test.stdout).into_owned();
    assert!(test.status.success(), "{tested}");
    said
}

fn learned(t: &TmpDir) -> String {
    std::fs::read_to_string(t.path().join(".grasp/learned.lp")).unwrap_or_default()
}

/// What `check` says of the rule `id` now.
fn found(t: &TmpDir, id: &str) -> bool {
    let out = run_grasp(t.path(), &["check"]);
    String::from_utf8_lossy(&out.stdout).contains(&format!("[{id}]"))
}

#[test]
fn what_the_root_package_does_is_not_allowed_everywhere() {
    let t = TmpDir::new("first-root");
    t.write("go.mod", "module example.com/shop\n");
    let run = "import \"os/exec\"\n\nfunc Run() error { return exec.Command(\"true\").Run() }\n";
    t.write("shop.go", &format!("package shop\n\n{run}"));
    for i in 0..30 {
        let text = format!("package p{i}\n\nconst X = {i}\n");
        t.write(&format!("p{i}/x.go"), &text);
    }
    let said = init(&t);
    assert!(
        said.contains("processes     only in example.com/shop"),
        "{said}"
    );
    assert!(!found(&t, "processes"));
    t.write("p7/run.go", &format!("package p7\n\n{run}"));
    assert!(found(&t, "processes"), "{}", learned(&t));
}

/// Sixty modules, `n` of which hold `text`.
fn modules(name: &str, n: usize, text: &str) -> TmpDir {
    let t = TmpDir::new(name);
    for i in 0..60 {
        let text = if i < n {
            text.to_string()
        } else {
            format!("export const x{i} = {i};\n")
        };
        t.write(&format!("src/m{i}.ts"), &text);
    }
    t
}

#[test]
fn vite_reads_the_environment_too() {
    let read = "export const url = import.meta.env.VITE_URL;\n";
    let t = modules("first-vite-many", 12, read);
    t.write("server.ts", "export const port = process.env.PORT;\n");
    init(&t);
    assert!(!learned(&t).contains("env-access"), "{}", learned(&t));

    let t = modules("first-vite-one", 1, read);
    init(&t);
    assert!(!found(&t, "env-access"));
    t.write("src/m9.ts", read);
    assert!(found(&t, "env-access"), "{}", learned(&t));
}

#[test]
fn a_program_is_started_by_fork_and_by_a_wrapped_exec() {
    let wrapped = "import { exec } from 'node:child_process';\nimport { promisify } from \
                   'node:util';\nexport const run = promisify(exec);\n";
    let forked = "import { fork } from 'node:child_process';\nexport const p = fork('x.js');\n";
    let t = modules("first-exec", 1, wrapped);
    t.write("src/worker.ts", forked);
    let said = init(&t);
    assert!(
        said.contains("processes     only in src/m0, src/worker"),
        "{said}"
    );
}

#[test]
fn functions_that_components_use_are_not_unused() {
    let t = TmpDir::new("first-vue");
    t.write(
        "src/cart.ts",
        "export function useCart() {\n  return 1;\n}\n",
    );
    t.write(
        "src/Cart.vue",
        "<script setup lang=\"ts\">\nimport { useCart } from './cart';\nuseCart();\n</script>\n",
    );
    t.write("tools/a.py", "def unused():\n    return 1\n");
    let said = init(&t);
    assert!(
        said.contains("no-unused-functions   1  tools/a.py:1"),
        "{said}"
    );
}

#[test]
fn javascript_is_called_so() {
    let t = TmpDir::new("first-js");
    t.write("index.js", "module.exports = 1;\n");
    t.write("lib/a.mjs", "export const a = 1;\n");
    let said = init(&t);
    assert_eq!(said.lines().next(), Some("Read 2 files of JavaScript"));
    t.write("lib/b.ts", "export const b = 1;\n");
    let out = run_grasp(t.path(), &["scan"]);
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert_eq!(
        said.lines().next(),
        Some("Read 2 files of JavaScript and 1 file of TypeScript")
    );
}

#[test]
fn a_word_that_names_of_classes_end_in_is_said_once() {
    let t = TmpDir::new("first-words");
    let mut text = String::new();
    for base in ["Base", "Local"] {
        text.push_str(&format!("class {base}Handler:\n    pass\n\n\n"));
        for i in 0..8 {
            let name = format!("{base}{}Handler", char::from(b'A' + i));
            text.push_str(&format!("class {name}({base}Handler):\n    pass\n\n\n"));
        }
    }
    t.write("app/handlers.py", &text);
    let said = init(&t);
    assert!(said.contains("class-names   ...Handler\n"), "{said}");
}
