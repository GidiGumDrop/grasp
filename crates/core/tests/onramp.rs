//! From a codebase without rules to one that keeps them: init, history, connect, the hooks, and
//! what there is to look at on the way.

mod common;

use common::{TmpDir, grasp_bin, run_git, run_grasp};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const CLIENT: &str = "\
import subprocess

import redis


def get(key: str) -> bytes:
    return redis.Redis().get(key)


def run(name: str) -> None:
    subprocess.run([name], check=True)
";

/// A module that goes through the client, as all of them do.
fn feature(name: &str) -> String {
    format!(
        "from app.redis_store import get, run\n\n\ndef {name}() -> bytes:\n    run(\"{name}\")\n    \
         return get(\"/{name}\")\n"
    )
}

/// Enough of them for what none does to mean something.
fn features() -> Vec<String> {
    let things = [
        "ads", "bills", "carts", "deals", "events", "files", "goods", "hosts",
    ];
    let verbs = ["drop", "list", "make", "sync"];
    let all = things
        .iter()
        .flat_map(|t| verbs.map(|v| format!("{v}_{t}")));
    all.collect()
}

/// A repository with a few conventions, and one commit that broke a rule.
fn project(name: &str) -> TmpDir {
    let t = TmpDir::new(name);
    t.write("pyproject.toml", "[project]\nname = \"app\"\n[tool.ruff]\n");
    t.write("AGENTS.md", "# Guide\n\nUse the client.\n");
    t.write("app/__init__.py", "");
    t.write("app/redis_store.py", CLIENT);
    let features = features();
    for name in &features {
        t.write(&format!("app/{name}.py"), &feature(name));
    }
    let calls: String = features
        .iter()
        .map(|n| format!("def test_{n}():\n    assert {n}() == b\"\"\n\n\n"))
        .collect();
    let imports: String = features
        .iter()
        .map(|n| format!("from app.{n} import {n}\n"))
        .collect();
    t.write("tests/test_app.py", &format!("{imports}\n\n{calls}"));
    t.write("vendor/lib.py", "def f(x):\n    return eval(x)\n");
    run_git(t.path(), &["init", "-q", "-b", "main"]);
    commit(&t, "Start");
    t.write(
        "app/list_ads.py",
        &feature("list_ads")
            .replace("    run(", "    try:\n        run(")
            .replace(
                "    return",
                "    except Exception:\n        pass\n    return",
            ),
    );
    commit(&t, "Hide what goes wrong");
    t.write("README.md", "An app.\n");
    commit(&t, "Say what it is");
    t
}

fn commit(t: &TmpDir, title: &str) {
    run_git(t.path(), &["add", "-A"]);
    run_git(t.path(), &["commit", "-q", "-m", title]);
}

fn text(out: &Output) -> String {
    let err = String::from_utf8_lossy(&out.stderr);
    format!("{}{err}", String::from_utf8_lossy(&out.stdout))
}

/// Run in `dir`, with `input`, and expect this exit code.
fn run_in(dir: &Path, args: &[&str], input: &str, code: i32) -> String {
    let mut run = Command::new(grasp_bin())
        .env("GRASP_CACHE_DIR", env!("CARGO_TARGET_TMPDIR"))
        .env("GRASP_NO_SERVER", "1")
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    run.stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = run.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(code), "{args:?}\n{}", text(&out));
    text(&out)
}

#[test]
fn init_learns_accepts_and_shows_what_it_would_have_flagged() {
    let t = project("init");
    let said = run_in(t.path(), &["init"], "", 0);
    assert!(said.is_ascii() && !said.contains('\x1b'), "{said}");
    assert!(
        said.lines().next().unwrap().ends_with("35 files of Python"),
        "{said}"
    );
    for part in [
        "Left out, not written here: vendor/*",
        "redis only in app.redis_store",
        "only in app.redis_store",
        "error    no-swallowed-errors   1  app/list_ads.py:7",
        "Hide what goes wrong",
        "accepted in baseline.lp",
        "Keep ruff",
        "Then turn every rule in AGENTS.md",
    ] {
        assert!(said.contains(part), "no `{part}` in\n{said}");
    }
    assert!(!said.contains("Say what it is"), "{said}");

    run_in(t.path(), &["check", "--base", "HEAD"], "", 0);
    run_in(t.path(), &["test"], "", 0);
    let again = run_in(t.path(), &["init"], "", 2);
    assert!(again.contains(".grasp is there already"), "{again}");

    // Going around the client is new, and so is starting a program elsewhere.
    t.write(
        "app/list_deals.py",
        "import subprocess\n\nimport redis\n\n\ndef list_deals() -> bytes:\n    \
         subprocess.run([\"deals\"], check=True)\n    return redis.Redis().get(\"deals\")\n",
    );
    let found = run_in(t.path(), &["check"], "", 1);
    assert!(
        found.contains("error[gateways]") && found.contains("error[processes]"),
        "{found}"
    );
}

#[test]
fn packs_are_added_to_rules_that_are_there() {
    let t = project("packs");
    let packs = run_in(t.path(), &["init", "--list-packs"], "", 0);
    assert!(packs.contains("security") && packs.contains("fastapi"));
    run_in(t.path(), &["init", "--no-baseline"], "", 0);
    assert!(!t.path().join(".grasp/baseline.lp").exists());
    assert!(!t.path().join(".grasp/size.lp").exists());
    let said = run_in(t.path(), &["init", "--pack", "size"], "", 0);
    assert!(said.starts_with("Added size:"), "{said}");
    run_in(t.path(), &["test"], "", 0);
    let said = run_in(t.path(), &["init", "--pack", "nope"], "", 2);
    assert!(said.contains("there is no pack `nope`"));
}

#[test]
fn init_needs_code_but_no_history() {
    let t = TmpDir::new("bare");
    let said = run_in(t.path(), &["init"], "", 2);
    assert!(said.contains("there is no Python, TypeScript, JavaScript, Rust, Go or Bash here"));
    t.write("a.py", "print(1)\n");
    let said = run_in(t.path(), &["init"], "", 0);
    assert!(said.contains("No history here to look at"), "{said}");
}

#[test]
fn history_tells_which_commits_broke_a_rule() {
    let t = project("history");
    run_in(t.path(), &["init"], "", 0);
    let said = run_in(t.path(), &["history"], "", 0);
    assert!(said.contains("1 of the last 2 commits"), "{said}");
    assert!(
        said.contains("no-swallowed-errors app/list_ads.py:7  except Exception:"),
        "{said}"
    );
    let said = run_in(t.path(), &["history", "--commits", "1"], "", 0);
    assert!(said.contains("Nothing"), "{said}");
}

#[test]
fn a_deleted_test_is_quoted_from_the_revision_that_had_it() {
    let t = project("deleted");
    run_in(t.path(), &["init"], "", 0);
    commit(&t, "Add rules");
    t.write("tests/test_app.py", "# Nothing\n# to\n# see\n");
    let said = run_in(t.path(), &["check", "--base", "HEAD"], "", 1);
    assert!(said.contains("error[no-deleted-tests]") && !said.contains("matches nothing"));
    assert!(said.contains("def test_list_ads():"), "{said}");
}

#[test]
fn alone_grasp_says_where_things_stand() {
    let t = project("status");
    let said = run_in(t.path(), &[], "", 0);
    assert!(
        said.contains("grasp init") && !said.contains("grasp check  "),
        "{said}"
    );
    run_in(t.path(), &["init"], "", 0);
    let said = run_in(t.path(), &[], "", 0);
    assert!(
        said.contains(" rules in .grasp, 1 accepted finding\n"),
        "{said}"
    );
    assert!(said.contains("Nothing runs them by itself yet"), "{said}");
}

#[test]
fn rules_can_be_looked_at() {
    let t = project("look");
    run_in(t.path(), &["init"], "", 0);
    let list = run_in(t.path(), &["rules"], "", 0);
    assert!(list.contains("(1 finding accepted)"), "{list}");
    let deleted = list
        .lines()
        .find(|l| l.contains("no-deleted-tests"))
        .unwrap();
    assert!(deleted.ends_with("(needs --base)"), "{deleted}");
    let learned = list.lines().find(|l| l.contains(" gateways ")).unwrap();
    assert!(!learned.contains("--base"), "{learned}");

    let one = run_in(t.path(), &["explain", "no-swallowed-errors"], "", 0);
    for part in [
        "error[no-swallowed-errors]",
        ".grasp/errors.lp:",
        "Why  ",
        "violation(\"no-swallowed-errors\"",
        "Examples .grasp/fixtures/no-swallowed-errors",
        "Finds 1 place (1 accepted)",
        "app/list_ads.py:7  except Exception:",
    ] {
        assert!(one.contains(part), "no `{part}` in\n{one}");
    }
    assert!(!one.contains("title("), "{one}");
    let none = run_in(t.path(), &["explain", "nope"], "", 2);
    assert!(none.contains("there is no rule `nope`"));
}

#[test]
fn a_rule_can_be_turned_off() {
    let t = project("off");
    run_in(t.path(), &["init", "--no-baseline"], "", 0);
    run_in(t.path(), &["check"], "", 1);
    let settings = t.path().join(".grasp/settings.lp");
    let old = std::fs::read_to_string(&settings).unwrap();
    std::fs::write(&settings, format!("{old}\noff(\"no-swallowed-errors\").\n")).unwrap();
    run_in(t.path(), &["check"], "", 0);
    let said = run_in(t.path(), &["rules"], "", 0);
    assert!(
        said.contains("Turned off: ") && said.contains("no-swallowed-errors"),
        "{said}"
    );
    let said = run_in(t.path(), &["explain", "no-swallowed-errors"], "", 2);
    assert!(said.contains("is turned off"), "{said}");
    std::fs::write(&settings, format!("{old}\noff(\"nope\").\n")).unwrap();
    let said = run_in(t.path(), &["check"], "", 2);
    assert!(
        said.contains("off(\"nope\"): there is no such rule"),
        "{said}"
    );
}

#[test]
fn facts_can_be_looked_at() {
    let t = project("facts");
    let all = run_in(t.path(), &["facts"], "", 0);
    assert!(
        all.contains("target(At, S)\n    what it calls, resolved"),
        "{all}"
    );
    assert!(all.contains("What a rule file must define") && !all.contains("|---"));
    let one = run_in(t.path(), &["facts", "target"], "", 0);
    assert_eq!(one, "target(At, S)\n    what it calls, resolved\n");
    let seen = run_in(
        t.path(),
        &["facts", "target", "--path", "app/list_bills.py"],
        "",
        0,
    );
    let calls: Vec<&str> = seen.lines().collect();
    assert_eq!(calls.len(), 2, "{seen}");
    assert!(
        calls[0].contains("\"app/list_bills.py\",5,")
            && calls[0].ends_with("\"app.redis_store.run\").")
    );
    assert!(
        calls[1].contains("\"app/list_bills.py\",6,")
            && calls[1].ends_with("\"app.redis_store.get\").")
    );
    run_in(t.path(), &["facts", "nope"], "", 2);
    run_in(t.path(), &["facts", "--path", "README.md"], "", 2);
}

#[test]
fn connecting_adds_to_what_is_there() {
    let t = project("connect");
    let said = run_in(t.path(), &["connect", "git"], "", 2);
    assert!(said.contains("Create one with grasp init"), "{said}");
    run_in(t.path(), &["init"], "", 0);
    let off = run_in(t.path(), &["connect"], "", 0);
    assert_eq!(
        off.lines().filter(|l| l.starts_with("off")).count(),
        9,
        "{off}"
    );

    t.write(".claude/settings.json", "{\"model\": \"x\"}");
    t.write("CLAUDE.md", "@AGENTS.md\n");
    run_in(t.path(), &["connect", "claude", "git", "github"], "", 0);
    let read = |p: &str| std::fs::read_to_string(t.path().join(p)).unwrap();
    let settings = read(".claude/settings.json");
    assert!(settings.contains("\"model\": \"x\"") && settings.contains("grasp hook stop"));
    let agents = read("AGENTS.md");
    assert!(agents.starts_with("# Guide\n\nUse the client.\n\n<!-- grasp -->\n## Code rules"));
    assert_eq!(read("CLAUDE.md"), "@AGENTS.md\n");
    let workflow = read(".github/workflows/grasp.yml");
    assert!(workflow.contains("branches: [main]"));
    let version = env!("CARGO_PKG_VERSION");
    assert!(workflow.contains(&format!("GidiGumDrop/grasp@v{version}")));
    assert!(workflow.contains(&format!("version: v{version}")));
    let hook = read(".git/hooks/pre-commit");
    assert_eq!(hook, "#!/bin/sh\nexec grasp check --base HEAD\n");

    let on = run_in(t.path(), &["connect"], "", 0);
    assert_eq!(
        on.lines().filter(|l| l.starts_with("on")).count(),
        4,
        "{on}"
    );
    run_in(
        t.path(),
        &["connect", "claude", "agents", "git", "github"],
        "",
        0,
    );
    assert_eq!(read(".claude/settings.json"), settings);
    assert_eq!(read("AGENTS.md"), agents);
}

#[test]
fn connecting_leaves_other_hooks_alone() {
    let t = project("hooks");
    run_in(t.path(), &["init"], "", 0);
    t.write(".husky/pre-commit", "npm test\n");
    let said = run_in(t.path(), &["connect", "git"], "", 0);
    assert!(
        said.contains("Add this line to .husky/pre-commit"),
        "{said}"
    );
    t.write(".pre-commit-config.yaml", "repos: []\n");
    let said = run_in(t.path(), &["connect", "git"], "", 0);
    assert!(said.contains("entry: grasp check --base HEAD"), "{said}");
    assert!(!t.path().join(".git/hooks/pre-commit").exists());
    t.write(".claude/settings.json", "// mine\n{}");
    let said = run_in(t.path(), &["connect", "claude"], "", 0);
    assert!(said.contains("Not done"), "{said}");
}

#[test]
fn an_agent_hears_of_what_it_broke() {
    let t = project("agent");
    let root = t.path().to_str().unwrap();
    let edited = |file: &str| {
        format!("{{\"cwd\": \"{root}\", \"tool_input\": {{\"file_path\": \"{root}/{file}\"}}}}")
    };
    // Without rules there is nothing to say.
    assert_eq!(
        run_in(t.path(), &["hook", "edit"], &edited("app/list_ads.py"), 0),
        ""
    );
    run_in(t.path(), &["init"], "", 0);
    assert_eq!(
        run_in(t.path(), &["hook", "edit"], &edited("app/list_ads.py"), 0),
        ""
    );
    let broken = feature("list_bills").replace("    run(\"list_bills\")", "    eval(\"bills\")");
    t.write("app/list_bills.py", &broken);
    let said = run_in(t.path(), &["hook", "edit"], &edited("app/list_bills.py"), 2);
    assert!(
        said.contains("error[no-eval]") && said.contains("app/list_bills.py:5"),
        "{said}"
    );
    assert_eq!(
        run_in(t.path(), &["hook", "edit"], &edited("README.md"), 0),
        ""
    );
    run_in(t.path(), &["hook", "stop"], "{}", 2);
    let said = run_in(
        t.path(),
        &["hook", "stop"],
        "{\"stop_hook_active\": true}",
        0,
    );
    assert!(said.starts_with("{\"systemMessage\":"), "{said}");
    run_in(t.path(), &["hook"], "", 2);
}

#[test]
fn an_agent_does_not_answer_for_what_was_there_before() {
    let t = project("before");
    run_in(t.path(), &["init"], "", 0);
    // Nobody accepted what list_ads does.
    t.write(".grasp/baseline.lp", "");
    commit(&t, "Rules");
    run_in(t.path(), &["check"], "", 1);
    assert_eq!(run_in(t.path(), &["hook", "stop"], "{}", 0), "");
    let broken = feature("list_bills").replace("    run(\"list_bills\")", "    eval(\"bills\")");
    t.write("app/list_bills.py", &broken);
    let said = run_in(t.path(), &["hook", "stop"], "{}", 2);
    assert!(said.contains("app/list_bills.py:5"), "{said}");
    assert!(!said.contains("list_ads"), "{said}");
    // Once more of the same in the same place is new.
    run_git(t.path(), &["checkout", "-q", "app"]);
    let twice = "    except Exception:\n        pass\n    try:\n        run(\"x\")\n    \
                 except Exception:\n        pass\n";
    let once = "    except Exception:\n        pass\n";
    let ads = std::fs::read_to_string(t.path().join("app/list_ads.py")).unwrap();
    t.write("app/list_ads.py", &ads.replace(once, twice));
    let said = run_in(t.path(), &["hook", "stop"], "{}", 2);
    assert!(said.contains("app/list_ads.py"), "{said}");
}

#[test]
fn what_a_branch_broke_stays_broken_once_it_is_committed() {
    let t = project("branch");
    run_in(t.path(), &["init"], "", 0);
    commit(&t, "Rules");
    run_git(t.path(), &["checkout", "-qb", "feature"]);
    let broken = feature("list_bills").replace("    run(\"list_bills\")", "    eval(\"bills\")");
    t.write("app/list_bills.py", &broken);
    commit(&t, "Break a rule");
    let said = run_in(t.path(), &["hook", "stop"], "{}", 2);
    assert!(said.contains("app/list_bills.py:5"), "{said}");
}

#[test]
fn an_agent_that_works_through_a_link_hears_of_it_too() {
    let t = project("linked");
    run_in(t.path(), &["init"], "", 0);
    let broken = feature("list_bills").replace("    run(\"list_bills\")", "    eval(\"bills\")");
    t.write("app/list_bills.py", &broken);
    let elsewhere = TmpDir::new("link");
    let link = elsewhere.path().join("project");
    std::os::unix::fs::symlink(t.path(), &link).unwrap();
    let edited = |file: &str| {
        let at = link.display();
        format!("{{\"cwd\": \"{at}\", \"tool_input\": {{\"file_path\": \"{at}/{file}\"}}}}")
    };
    let said = run_in(&link, &["hook", "edit"], &edited("app/list_bills.py"), 2);
    assert!(said.contains("error[no-eval]"), "{said}");
    assert_eq!(
        run_in(&link, &["hook", "edit"], &edited("README.md"), 0),
        ""
    );
}

#[test]
fn the_version_is_known() {
    let out = run_grasp(&["--version"]);
    assert_eq!(text(&out), format!("grasp {}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn scan_leaves_no_rules_or_cache_and_respects_existing_files() {
    let t = project("scan");
    let root = t.path();
    let before = run_git(root, &["status", "--porcelain", "-uall"]).stdout;
    let result = run_in(root, &["scan", "--commits", "2"], "", 0);
    assert!(
        result.contains("app.redis_store") && result.contains("Previewed"),
        "{result}"
    );
    assert!(
        result.contains("Hide what goes wrong") && result.contains("no-swallowed-errors"),
        "{result}"
    );
    assert_eq!(
        run_git(root, &["status", "--porcelain", "-uall"]).stdout,
        before
    );
    assert!(!root.join(".grasp").exists());
    t.write(".grasp/keep.lp", "% local file");
    let result = run_in(root, &["scan", "--commits", "0"], "", 0);
    assert!(!result.contains("would have flagged"));
    assert_eq!(
        std::fs::read_to_string(root.join(".grasp/keep.lp")).unwrap(),
        "% local file"
    );
    assert_eq!(std::fs::read_dir(root.join(".grasp")).unwrap().count(), 1);
}

#[test]
fn guidance_names_the_wrapper_and_a_budget_keeps_whole_rules() {
    let t = project("compact");
    let root = t.path();
    run_in(root, &["init"], "", 0);
    t.write("app/list_bills.py", "import redis\n");
    let spec = run_in(root, &["spec", "--path", "app/list_bills.py"], "", 0);
    let brief = run_in(
        root,
        &["spec", "--path", "app/list_bills.py", "--budget", "60"],
        "",
        0,
    );
    let check = run_in(root, &["check"], "", 1);
    for text in [&spec, &brief, &check] {
        assert!(
            text.contains("import redis only in app.redis_store"),
            "{text}"
        );
    }
    assert!(
        brief.starts_with("[error] gateways") && brief.split_whitespace().count() <= 60,
        "{brief}"
    );
    let short = run_in(root, &["spec", "--compact"], "", 0);
    assert!(!short.contains("Why:") && short.len() < spec.len());
}

#[test]
fn an_auto_base_catches_a_committed_regression_and_allows_an_override() {
    let t = TmpDir::new("auto-base");
    let root = t.path();
    run_git(root, &["init", "-b", "main"]);
    t.write(
        "test_cart.py",
        "def test_total():\n    assert total(0) == 0\n    assert total(1) == 7\n",
    );
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "original"]);
    run_git(root, &["switch", "-c", "feature"]);
    run_in(root, &["init"], "", 0);
    t.write(
        "test_cart.py",
        "def test_total():\n    assert total(0) == 0\n",
    );
    run_git(root, &["commit", "-am", "lose one assertion"]);
    let said = run_in(root, &["check", "--base", "auto"], "", 1);
    assert!(said.contains("no-weakened-tests"), "{said}");
    run_in(root, &["check", "--base", "HEAD"], "", 0);
    run_in(root, &["connect", "agents"], "", 0);
    let guide = std::fs::read_to_string(root.join("AGENTS.md")).unwrap();
    assert!(guide.contains("--base auto") && guide.contains("--compact"));
}

#[test]
fn test_rule_filters_examples_and_rejects_mistyped_ids() {
    let t = TmpDir::new("one-rule");
    t.write("a.py", "x = 1\n");
    run_in(t.path(), &["init"], "", 0);
    let said = run_in(t.path(), &["test", "--rule", "no-eval", "-v"], "", 0);
    assert!(
        said.contains("no-eval/") && said.contains("for 1 rule") && !said.contains("tests-assert/"),
        "{said}"
    );
    run_in(t.path(), &["test", "--rule", "no-such-rule"], "", 2);
}

#[test]
fn agents_can_limit_guidance_and_inspect_or_test_a_single_rule() {
    let t = project("mcp-guidance");
    let root = t.path();
    run_in(root, &["init"], "", 0);
    t.write("app/list_bills.py", "import redis\n");
    let requests = r#"{"id":1,"method":"tools/call","params":{"name":"grasp_spec","arguments":{"path":"app/list_bills.py","budget":50}}}
{"id":2,"method":"tools/call","params":{"name":"grasp_test","arguments":{"rule":"gateways"}}}
{"id":3,"method":"tools/call","params":{"name":"grasp_explain","arguments":{"rule":"gateways"}}}
{"id":4,"method":"tools/call","params":{"name":"grasp_spec","arguments":{"budget":-1}}}
{"id":5,"method":"tools/call","params":{"name":"grasp_test","arguments":{"rule":false}}}
"#;
    let out = run_in(root, &["mcp"], requests, 0);
    let lines: Vec<_> = out.lines().collect();
    assert_eq!(lines.len(), 5, "{out}");
    assert!(
        lines[0].contains("[error] gateways") && !lines[0].contains("Why:"),
        "{out}"
    );
    assert!(lines[1].contains("for 1 rule"), "{out}");
    assert!(lines[2].contains("app.redis_store"), "{out}");
    assert!(lines[3].contains("nonnegative integer"), "{out}");
    assert!(lines[4].contains("expected a rule ID"), "{out}");
    let tiny = run_in(root, &["spec", "--budget", "2"], "", 0);
    assert!(tiny.contains("omitted") && tiny.split_whitespace().count() == 2);
}

#[test]
fn editors_get_one_location_per_new_finding_with_the_usual_exit_code() {
    let t = TmpDir::new("diagnostics");
    t.write("app.py", "x = eval(input())\n");
    run_in(t.path(), &["init"], "", 0);
    let args = &["check", "--format", "gcc", "--errors-only"];
    assert_eq!(run_in(t.path(), args, "", 0), "");
    t.write("app.py", "x = eval(input())\ny = eval(other)\n");
    let line = run_in(t.path(), args, "", 1);
    assert_eq!(line.lines().count(), 1, "{line}");
    assert!(line.starts_with("app.py:2: error: [no-eval]"), "{line}");
    assert!(line.contains("Parse the text"), "{line}");
}

#[test]
fn library_clients_can_preview_then_adopt_without_changing_directories() {
    let t = project("library-guidance");
    let run = |args: &[&str]| {
        let flags: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let mut a = grasp_core::options::parse(&flags).ok().unwrap();
        a.root = t.path().to_path_buf();
        a.no_cache = true;
        let mut text = vec![];
        let code = grasp_core::cli::run(&a, &mut text, None).ok().unwrap();
        (code, String::from_utf8(text).unwrap())
    };
    let (code, preview) = run(&["scan", "--commits", "1"]);
    assert_eq!(code, 0);
    assert!(preview.contains("app.redis_store"));
    assert!(!t.path().join(".grasp").exists());
    assert_eq!(run(&["init"]).0, 0);
    t.write("app/cart.py", "import redis\n");
    let (code, diag) = run(&["check", "--format", "gcc"]);
    assert_eq!(code, 1);
    assert!(diag.contains("app/cart.py:1: error: [gateways]"));
    let (code, spec) = run(&["spec", "--path", "app/cart.py", "--budget", "50"]);
    assert_eq!(code, 0);
    assert!(spec.starts_with("[error] gateways"));
    assert_eq!(run(&["test", "--rule", "gateways"]).0, 0);
}

/// What Claude Code tells the hook of an edit of `file`.
fn edit_of(t: &TmpDir, file: &str) -> String {
    let root = t.path().display();
    format!("{{\"cwd\": \"{root}\", \"tool_input\": {{\"file_path\": \"{root}/{file}\"}}}}")
}

#[test]
fn a_test_removed_on_purpose_is_told_of_where_it_was() {
    let t = project("removed");
    run_in(t.path(), &["init"], "", 0);
    t.write(
        ".grasp/unsure.lp",
        "rule(\"unsure\", error). applies(\"unsure\", \"*\"). title(\"unsure\", \"T\"). why(\"unsure\", \"W\").
fix(\"unsure\", \"F\"). scope(\"unsure\", M) :- module(M,_,_). on_unknown(\"unsure\", block).
unknown(\"unsure\", T, was(At)) :- was(test(T)), was(def(T,_,_,At)), not test(T).\n",
    );
    commit(&t, "Rules");
    run_git(t.path(), &["checkout", "-qb", "feature"]);
    t.write("tests/test_app.py", "# Nothing\n");
    commit(&t, "Remove a test");
    let hook =
        |event: &str, input: &str, code: i32| run_in(t.path(), &["hook", event], input, code);
    assert_eq!(hook("edit", &edit_of(&t, "app/list_ads.py"), 0), "");
    for (event, input) in [
        ("edit", edit_of(&t, "tests/test_app.py")),
        ("stop", "{}".into()),
    ] {
        let said = hook(event, &input, 2);
        assert!(said.contains("error[no-deleted-tests]"), "{event}: {said}");
    }
    // What is wrong with the code itself is told of wherever it is.
    let broken = feature("list_bills").replace("    run(\"list_bills\")", "    eval(\"bills\")");
    t.write("app/list_bills.py", &broken);
    let said = hook("edit", &edit_of(&t, "app/list_ads.py"), 2);
    assert!(
        said.contains("error[no-eval]") && !said.contains("no-deleted-tests"),
        "{said}"
    );
    assert!(!said.contains("[unsure]"), "{said}");
    let said = hook("stop", "{}", 2);
    assert!(said.contains("undecided[unsure]"), "{said}");
}

#[test]
fn an_agent_reads_errors_first_and_a_terminal_ends_with_them() {
    let t = project("order");
    run_in(t.path(), &["init"], "", 0);
    commit(&t, "Rules");
    let broken = feature("list_bills").replace("    run(\"list_bills\")", "    eval(\"bills\")");
    t.write("app/list_bills.py", &format!("{broken}\n\ndef nobody_calls_this(x: int) -> int:\n    y = x + 1\n    print(y)\n    return y * x\n"));
    let order = |said: &str| {
        let at = |what: &str| {
            said.find(what)
                .unwrap_or_else(|| panic!("no {what} in\n{said}"))
        };
        at("error[no-eval]") < at("warning[")
    };
    assert!(order(&run_in(t.path(), &["hook", "stop"], "{}", 2)));
    assert!(!order(&run_in(
        t.path(),
        &["check", "--base", "auto"],
        "",
        1
    )));
}

#[test]
fn the_rules_can_name_the_branch_that_work_is_merged_into() {
    let t = project("merged-into");
    t.write(
        "tests/test_more.py",
        "def test_kept():\n    assert 1 == 1\n",
    );
    run_in(t.path(), &["init"], "", 0);
    commit(&t, "Rules");
    // `origin/HEAD` is on main, and dev is ahead of it by a test less.
    run_git(
        t.path(),
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    run_git(
        t.path(),
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    run_git(t.path(), &["checkout", "-qb", "feature"]);
    t.write("tests/test_app.py", "# Nothing\n");
    commit(&t, "Remove a test");
    run_git(t.path(), &["update-ref", "refs/remotes/origin/dev", "HEAD"]);
    let auto = ["check", "--base", "auto"];
    let said = run_in(t.path(), &auto, "", 1);
    assert!(said.contains("error[no-deleted-tests]"), "{said}");
    run_in(t.path(), &["hook", "stop"], "{}", 2);
    // A clone can still have the name of a main branch that was there once.
    let gone = [
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/master",
    ];
    run_git(t.path(), &gone);
    run_in(t.path(), &auto, "", 1);
    let main = "refs/remotes/origin/main";
    run_git(
        t.path(),
        &["symbolic-ref", "refs/remotes/origin/HEAD", main],
    );

    let settings = t.path().join(".grasp/settings.lp");
    let old = std::fs::read_to_string(&settings).unwrap();
    t.write(
        ".grasp/settings.lp",
        &format!("{old}\nbase_branch(\"dev\").\n"),
    );
    run_in(t.path(), &auto, "", 0);
    assert_eq!(run_in(t.path(), &["hook", "stop"], "{}", 0), "");
    // What went on this branch alone is found, though it is committed, and whatever tags there are.
    std::fs::remove_file(t.path().join("tests/test_more.py")).unwrap();
    commit(&t, "Remove another test");
    for name in ["dev", "origin/dev"] {
        run_git(t.path(), &["tag", name]);
    }
    for (args, code) in [(&auto[..], 1), (&["hook", "stop"], 2)] {
        let said = run_in(t.path(), args, "{}", code);
        assert!(said.contains("test_kept"), "{said}");
        assert!(!said.contains("test_list_ads"), "{said}");
    }

    // The workflow is written once, so not while nobody can tell for which branch.
    let named = std::fs::read_to_string(&settings).unwrap();
    t.write(".grasp/settings.lp", &format!("{named}\nbroken(\n"));
    run_in(t.path(), &["connect", "github"], "", 2);
    let workflow = t.path().join(".github/workflows/grasp.yml");
    assert!(!workflow.exists());
    t.write(".grasp/settings.lp", &named);
    run_in(t.path(), &["connect", "github"], "", 0);
    let workflow = std::fs::read_to_string(workflow).unwrap();
    assert!(workflow.contains("branches: [dev]"), "{workflow}");
    std::fs::remove_file(t.path().join(".github/workflows/grasp.yml")).unwrap();
    t.write(".grasp/settings.lp", "base_branch(\"!VERSION/c++\").\n");
    run_in(t.path(), &["connect", "github"], "", 0);
    let workflow = std::fs::read_to_string(t.path().join(".github/workflows/grasp.yml")).unwrap();
    let literal = r#"branches: ["\\!VERSION/c\\+\\+"]"#;
    assert!(workflow.contains(literal), "{workflow}");

    for (more, says) in [
        (
            "base_branch(\"main\").",
            "base_branch is `dev` already, not `main`",
        ),
        (
            "base_branch(dev).",
            "base_branch takes one quoted branch name",
        ),
        (
            "base_branch(\"dev~1\").",
            "base_branch takes one quoted branch name",
        ),
    ] {
        t.write(
            ".grasp/settings.lp",
            &format!("base_branch(\"dev\").\n{more}\n"),
        );
        let said = run_in(t.path(), &["check"], "", 2);
        assert!(said.contains(says), "{said}");
    }
}

#[test]
fn connected_hooks_leave_the_settings_as_they_are_written() {
    let t = project("settings");
    run_in(t.path(), &["init"], "", 0);
    let old = "{\n    \"enabledMcpjsonServers\": [\"gitlab\"],\n    \"hooks\": {\"Stop\": []},\n    \"n\": 1.0\n}\n";
    t.write(".claude/settings.json", old);
    run_in(t.path(), &["connect", "claude"], "", 0);
    let new = std::fs::read_to_string(t.path().join(".claude/settings.json")).unwrap();
    for line in old.lines().filter(|l| !l.contains("hooks") && l.len() > 1) {
        assert!(new.contains(line), "{line} is not in\n{new}");
    }
    // Both events and what is denied.
    let count = |what: &str| new.matches(what).count();
    assert_eq!((count("grasp hook"), count("baseline.lp")), (2, 2), "{new}");
}

#[test]
fn a_connected_hook_does_nothing_where_grasp_is_not_installed() {
    let t = project("not-installed");
    run_in(t.path(), &["init"], "", 0);
    run_in(t.path(), &["connect", "claude"], "", 0);
    let broken = feature("list_bills").replace("    run(\"list_bills\")", "    eval(\"bills\")");
    t.write("app/list_bills.py", &broken);
    let settings = std::fs::read_to_string(t.path().join(".claude/settings.json")).unwrap();
    let command = settings
        .lines()
        .find(|l| l.contains("grasp hook edit"))
        .unwrap();
    let command = command.split('"').nth(3).unwrap();
    let home = t.path().join("home");
    let bin = home.join(".local/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let hook = || {
        let mut run = Command::new("/bin/sh");
        run.args(["-c", command])
            .current_dir(t.path())
            .stdin(Stdio::null());
        run.env("HOME", &home).env("PATH", "/usr/bin:/bin");
        run.env("GRASP_CACHE_DIR", env!("CARGO_TARGET_TMPDIR"));
        let out = run.output().unwrap();
        (out.status.code(), text(&out))
    };
    assert_eq!(hook(), (Some(0), String::new()));
    std::os::unix::fs::symlink(grasp_bin(), bin.join("grasp")).unwrap();
    let (code, said) = hook();
    assert!(
        code == Some(2) && said.contains("error[no-eval]"),
        "{code:?} {said}"
    );
}

#[test]
fn a_job_for_gitlab_is_printed() {
    let t = project("gitlab");
    run_in(t.path(), &["init"], "", 0);
    let said = run_in(t.path(), &["connect", "gitlab"], "", 0);
    let version = format!("GRASP_VERSION: v{}", env!("CARGO_PKG_VERSION"));
    for part in [
        "add this job to .gitlab-ci.yml",
        &version,
        "- if: $CI_COMMIT_BRANCH == \"main\"",
        "grasp check --no-cache --base \"${CI_MERGE_REQUEST_DIFF_BASE_SHA:-HEAD}\"\n",
    ] {
        assert!(said.contains(part), "no `{part}` in\n{said}");
    }
    assert!(!t.path().join(".gitlab-ci.yml").exists());
    // The project can be a directory of the repository, and have any name.
    t.write("a: b/.grasp/settings.lp", "base_branch(\"{check}\").\n");
    let below = run_in(&t.path().join("a: b"), &["connect", "gitlab"], "", 0);
    assert!(below.contains("== \"{check}\"\n"), "{below}");
    assert!(
        below.contains("\\\"${CI_MERGE_REQUEST_DIFF_BASE_SHA:-HEAD}\\\" './a: b'\"\n"),
        "{below}"
    );
    t.write("quoted/.grasp/settings.lp", "base_branch(\"a\\\"b\").\n");
    let quoted = run_in(&t.path().join("quoted"), &["connect", "gitlab"], "", 0);
    assert!(quoted.contains("== 'a\"b'\n"), "{quoted}");
    let job = said.split_once(".gitlab-ci.yml\n").unwrap().1;
    t.write(".gitlab-ci.yml", job);
    let said = run_in(t.path(), &["connect", "gitlab"], "", 0);
    assert!(said.contains("connected already"), "{said}");
}

#[test]
fn connecting_cursor_codex_copilot_and_mcp_preserves_existing_files() {
    let t = project("connect-editors");
    run_in(t.path(), &["init"], "", 0);
    t.write(
        ".cursor/mcp.json",
        "{\n    \"mcpServers\": {\n        \"other\": {\"command\": \"x\"}\n    }\n}\n",
    );
    t.write(".codex/config.toml", "model = \"o3\"\n");
    t.write(".github/copilot-instructions.md", "# Existing\n");
    t.write(
        ".mcp.json",
        "{\n  \"mcpServers\": {\n    \"fs\": {\"command\": \"fs\"}\n  }\n}\n",
    );

    let run_lib = |args: &[&str]| {
        let argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let mut a = grasp_core::options::parse(&argv).ok().unwrap();
        a.root = t.path().to_path_buf();
        let mut out = vec![];
        let code = grasp_core::connect::run(&a, &mut out).ok().unwrap();
        (code, String::from_utf8(out).unwrap())
    };
    let (code, connected) = run_lib(&["connect", "cursor", "codex", "copilot", "mcp"]);
    assert_eq!(code, 0, "{connected}");
    assert!(connected.contains("Connected cursor"), "{connected}");
    assert!(connected.contains("Connected codex"), "{connected}");
    assert!(connected.contains("Connected copilot"), "{connected}");
    assert!(connected.contains("Connected mcp"), "{connected}");

    let read = |p: &str| std::fs::read_to_string(t.path().join(p)).unwrap();
    let cursor_rule = read(".cursor/rules/grasp.mdc");
    assert!(cursor_rule.contains("alwaysApply: true") && cursor_rule.contains("<!-- grasp -->"));
    let cursor_mcp = read(".cursor/mcp.json");
    assert!(cursor_mcp.contains("\"other\"") && cursor_mcp.contains("\"grasp\""));
    let codex_cfg = read(".codex/config.toml");
    assert!(codex_cfg.starts_with("model = \"o3\"\n\n[mcp_servers.grasp]"));
    assert!(read("AGENTS.md").contains("<!-- grasp -->"));
    let copilot = read(".github/copilot-instructions.md");
    assert!(copilot.starts_with("# Existing\n\n<!-- grasp -->"));
    let root_mcp = read(".mcp.json");
    assert!(root_mcp.contains("\"fs\"") && root_mcp.contains("\"grasp\""));

    let (code, again) = run_lib(&["connect", "cursor", "codex", "copilot", "mcp"]);
    assert_eq!(code, 0, "{again}");
    assert_eq!(again.matches("connected already").count(), 4, "{again}");

    let (code, status) = run_lib(&["connect"]);
    assert_eq!(code, 0, "{status}");
    for name in ["cursor", "codex", "copilot", "agents", "mcp"] {
        assert!(
            status
                .lines()
                .any(|l| l.starts_with("on") && l.contains(name)),
            "expected {name} on in\n{status}"
        );
    }

    // Malformed MCP JSON is left alone instead of overwritten.
    t.write(".mcp.json", "// comment\n{}");
    let (code, bad) = run_lib(&["connect", "mcp"]);
    assert_eq!(code, 0, "{bad}");
    assert!(bad.contains("Not done mcp"), "{bad}");
    assert_eq!(read(".mcp.json"), "// comment\n{}");

    // Wrong-typed MCP entry is not treated as connected.
    t.write(".mcp.json", "{\"mcpServers\": {\"grasp\": null}}\n");
    let (code, bad_type) = run_lib(&["connect", "mcp"]);
    assert_eq!(code, 0, "{bad_type}");
    assert!(bad_type.contains("Not done mcp"), "{bad_type}");

    // Codex ignores commented headers, recognizes quoted table keys, and leaves inline tables alone.
    t.write(".codex/config.toml", "# [mcp_servers.grasp]\n");
    let (code, added_codex) = run_lib(&["connect", "codex"]);
    assert_eq!(code, 0, "{added_codex}");
    assert!(added_codex.contains("Connected codex"), "{added_codex}");
    t.write(
        ".codex/config.toml",
        "[mcp_servers.\"grasp\"]\ncommand = \"grasp\"\n",
    );
    let (code, quoted_codex) = run_lib(&["connect", "codex"]);
    assert_eq!(code, 0, "{quoted_codex}");
    assert!(quoted_codex.contains("connected already"), "{quoted_codex}");
    t.write(
        ".codex/config.toml",
        "mcp_servers = { other = { command = \"x\" } }\n",
    );
    let (code, inline_codex) = run_lib(&["connect", "codex"]);
    assert_eq!(code, 0, "{inline_codex}");
    assert!(inline_codex.contains("Not done codex"), "{inline_codex}");
}
