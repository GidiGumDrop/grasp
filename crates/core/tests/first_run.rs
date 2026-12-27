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

/// A Go module whose packages in `internal/` its programs import, `money` only by way of the others.
fn go_programs(module: &str) -> TmpDir {
    let t = TmpDir::new("first-go");
    t.write("go.mod", &format!("module {module}\n"));
    t.write("internal/money/money.go", "package money\n\nconst X = 1\n");
    for name in ["orders", "bills"] {
        let text =
            format!("package {name}\n\nimport \"{module}/internal/money\"\n\nconst X = money.X\n");
        t.write(&format!("internal/{name}/{name}.go"), &text);
    }
    for dir in ["cmd/a", "cmd/b", "cmd/c", "tools/d", "tools/e", "tools/f"] {
        let text = format!(
            "package main\n\nimport (\n\t\"{module}/internal/bills\"\n\t\"{module}/internal/orders\"\n)\n\n\
             func main() {{ _, _ = orders.X, bills.X }}\n"
        );
        t.write(&format!("{dir}/main.go"), &text);
    }
    t
}

/// Adds a part `internal/{part}` that alone imports `package`, and programs that go through it.
fn wrap(t: &TmpDir, module: &str, part: &str, package: &str) {
    let text = format!("package {part}\n\nimport p \"{package}\"\n\nvar X = p.X\n");
    t.write(&format!("internal/{part}/{part}.go"), &text);
    for dir in ["cmd/a", "cmd/b", "tools/d"] {
        let import = format!("import \"{module}/internal/{part}\"");
        let text = format!("package main\n\n{import}\n\nvar Y = {part}.X\n");
        t.write(&format!("{dir}/more.go"), &text);
    }
}

#[test]
fn packages_of_the_go_module_itself_have_no_gateway() {
    let t = go_programs("shop");
    init(&t);
    assert!(!learned(&t).contains("gateway("), "{}", learned(&t));

    // Another language may have modules of the same names.
    for name in ["orders", "bills"] {
        t.write(&format!("shop/internal/{name}.ts"), "export const x = 1;\n");
    }
    std::fs::remove_dir_all(t.path().join(".grasp")).unwrap();
    init(&t);
    assert!(!learned(&t).contains("gateway("), "{}", learned(&t));

    // `v2` can be a directory, with or without a package of its own.
    let module = "github.com/acme/shop";
    for package in ["v2", "v2/api"] {
        let t = go_programs(module);
        let name = package.rsplit('/').next().unwrap();
        t.write(
            &format!("{package}/x.go"),
            &format!("package {name}\n\nvar X = 1\n"),
        );
        wrap(&t, module, "shop_adapter", &format!("{module}/{package}"));
        init(&t);
        assert!(!learned(&t).contains("gateway("), "{}", learned(&t));
    }
}

#[test]
fn a_package_from_outside_has_a_gateway_whatever_the_go_module_is_called() {
    for (module, package, part) in [
        ("net/portal", "net/http", "http_client"),
        (
            "github.com/acme/shop/v2",
            "github.com/acme/shop",
            "shop_adapter",
        ),
        (
            "github.com/acme/shop",
            "github.com/redis/go-redis/v9",
            "redis",
        ),
    ] {
        let t = go_programs(module);
        wrap(&t, module, part, package);
        // A module of the same name in another language says nothing of it.
        t.write(&format!("{package}.ts"), "export const x = 1;\n");
        init(&t);
        let gateway = format!("gateway(\"{package}\", \"{module}/internal/{part}\")");
        assert!(learned(&t).contains(&gateway), "{gateway}\n{}", learned(&t));
    }
}

#[test]
fn what_is_only_called_like_a_package_does_not_take_its_gateway() {
    // Beside the module, and called so for its directory alone.
    let t = go_programs("shop");
    wrap(&t, "shop", "http_client", "net/http");
    for (from, to) in [
        ("go.mod", "service/go.mod"),
        ("internal", "service/internal"),
        ("cmd", "service/cmd"),
        ("tools", "service/tools"),
    ] {
        std::fs::create_dir_all(t.path().join("service")).unwrap();
        std::fs::rename(t.path().join(from), t.path().join(to)).unwrap();
    }
    t.write("net/http/demo.go", "package http\n\nconst X = 1\n");
    init(&t);
    assert!(
        learned(&t).contains("gateway(\"net/http\""),
        "{}",
        learned(&t)
    );

    // An example that is a module below the package, and imports a part of itself.
    let redis = "github.com/redis/go-redis/v9";
    let t = go_programs("shop");
    wrap(&t, "shop", "redis_client", redis);
    t.write("examples/go.mod", &format!("module {redis}/examples\n"));
    t.write("examples/demo/x.go", "package demo\n\nconst X = 1\n");
    let text = format!("package main\n\nimport \"{redis}/examples/demo\"\n\nvar X = demo.X\n");
    t.write("examples/main.go", &text);
    init(&t);
    assert!(
        learned(&t).contains(&format!("gateway(\"{redis}\"")),
        "{}",
        learned(&t)
    );

    // One of several modules of a host, where all of them have one package's name.
    let platform = "git.example.com/platform";
    let t = go_programs(&format!("{platform}/shop"));
    wrap(
        &t,
        &format!("{platform}/shop"),
        "platform_client",
        &format!("{platform}/sdk"),
    );
    init(&t);
    assert!(!learned(&t).contains("gateway("), "{}", learned(&t));
    let t = go_programs("shop");
    wrap(&t, "shop", "platform_client", &format!("{platform}/sdk"));
    t.write(
        "telemetry/go.mod",
        &format!("module {platform}/telemetry\n"),
    );
    t.write("telemetry/x.go", "package telemetry\n\nconst X = 1\n");
    let text = format!(
        "package platform_client\n\nimport \"{platform}/telemetry\"\n\nvar Z = telemetry.X\n"
    );
    t.write("internal/platform_client/more.go", &text);
    init(&t);
    assert!(
        learned(&t).contains(&format!("gateway(\"{platform}\"")),
        "{}",
        learned(&t)
    );

    // A test in another language.
    let t = TmpDir::new("first-redis");
    t.write("app/redis_store.py", "import redis\nX = redis.X\n");
    for dir in ["cli", "jobs", "web"] {
        t.write(
            &format!("{dir}/u.py"),
            "from app.redis_store import X\nY = X\n",
        );
    }
    t.write(
        "redis.ts",
        "// Code generated by protoc. DO NOT EDIT.\nexport const x = 1;\n",
    );
    t.write(
        "tests/test.ts",
        "import { x } from '../redis';\nexport const y = x;\n",
    );
    init(&t);
    assert!(learned(&t).contains("gateway(\"redis\""), "{}", learned(&t));
}

/// The files below `dir` with this extension.
fn below(dir: &Path, extension: &str) -> Vec<std::path::PathBuf> {
    let mut out = vec![];
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(below(&path, extension));
        } else if path.extension().is_some_and(|e| e == extension) {
            out.push(path);
        }
    }
    out
}

#[test]
fn examples_in_go_are_as_its_formatter_has_them() {
    // A directory can have a name that a package cannot.
    for (dir, package) in [("audit", "audit"), ("2fa", "p2fa"), ("type", "ptype")] {
        let t = TmpDir::new("first-format");
        t.write("go.mod", "module shop\n");
        t.write(&format!("{dir}/audit.go"), "package audit\n\nconst X = 1\n");
        for i in 0..30 {
            let text = format!("package p{i}\n\nimport \"shop/{dir}\"\n\nconst X = audit.X\n");
            t.write(&format!("p{i}/x.go"), &text);
        }
        init(&t);
        assert!(learned(&t).contains(&format!("foundation(\"shop/{dir}\")")));
        let examples = below(&t.path().join(".grasp/fixtures/layers"), "go");
        let texts: Vec<String> = examples
            .iter()
            .map(|path| std::fs::read_to_string(path).unwrap())
            .collect();
        assert!(texts.contains(&format!("package {package}\n")), "{texts:?}");
        for text in texts {
            let ends_well = text.ends_with('\n') && !text.ends_with("\n\n");
            assert!(ends_well && !text.contains("\n\n\n"), "{text:?}");
        }
    }
}

/// What `spec` says of a file.
fn spec(t: &TmpDir, path: &str) -> String {
    let out = run_grasp(t.path(), &["spec", "--compact", "--path", path]);
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn what_was_learned_of_one_language_is_not_said_of_another() {
    let t = modules(
        "first-languages",
        1,
        "export const mode = process.env.MODE;\n",
    );
    t.write("go.mod", "module shop\n");
    t.write("money/money.go", "package money\n\nconst X = 1\n");
    init(&t);
    for rule in ["] processes", "] env-access", "] prints"] {
        let (go, ts) = (spec(&t, "money/money.go"), spec(&t, "src/new.tsx"));
        assert!(
            !go.contains(rule) && ts.contains(rule),
            "{rule}\n{go}\n{ts}"
        );
    }
    assert!(spec(&t, "money/money.go").contains("] no-deleted-tests"));
}
