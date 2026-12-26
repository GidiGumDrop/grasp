//! The Bash extractor and linker: facts checked by hand, scripts without an extension, and random
//! edits.

mod common;

use common::{Rng, TmpDir, check_incremental, everything, fresh_map, link_all, run_git, run_grasp};
use grasp_core::facts::{Facts, Patterns};
use grasp_core::options::Args;
use grasp_core::program::Program;
use grasp_core::{hook, source};
use std::collections::{BTreeMap, BTreeSet};

/// The facts with `part` in them, for a script at `run.sh`.
fn facts_with(script: &str, part: &str) -> Vec<String> {
    let all = link_all(&[("run.sh", script)]);
    all.into_iter().filter(|f| f.contains(part)).collect()
}

/// Checks that each of `facts` is true of `files`.
fn holds(files: &[(&str, &str)], facts: &[&str]) {
    let all = link_all(files);
    for f in facts {
        assert!(all.contains(*f), "missing fact: {f}");
    }
}

#[test]
fn functions_commands_and_what_a_sourced_script_defines() {
    let lib = "log() { echo \"$1\" >&2; }\n";
    let run = "#!/bin/bash
source \"$(dirname \"$0\")/../lib/log.sh\"

deploy() {
  local target=$1 mode=${2:-slow}
  log \"$target\"
  /usr/bin/rm -rf --one-file-system \"$target\"
}

deploy \"$HOME\"
\"$1\" x
";
    holds(
        &[("lib/log.sh", lib), ("bin/run", run)],
        &[
            r#"module("bin/run","bin/run",bash)"#,
            r#"module("lib/log.sh","lib/log.sh",bash)"#,
            r#"def("bin/run.deploy",function,"bin/run",at("bin/run",4,0))"#,
            r#"param("bin/run.deploy",0,"target")"#,
            r#"param("bin/run.deploy",1,"mode")"#,
            r#"optional("bin/run.deploy","mode")"#,
            r#"imports("bin/run","lib/log.sh",at("bin/run",2,0),top)"#,
            r#"target(at("bin/run",6,4),"lib/log.sh.log")"#,
            r#"target(at("bin/run",7,5),"rm")"#,
            r#"arg(at("bin/run",7,5),"-r",none)"#,
            r#"arg(at("bin/run",7,5),"--one-file-system",none)"#,
            r#"arg(at("bin/run",7,5),2,ref("bin/run.deploy.target"))"#,
            r#"target(at("bin/run",10,6),"bin/run.deploy")"#,
            r#"arg(at("bin/run",10,6),0,ref("env.HOME"))"#,
            r#"unresolved(at("bin/run",11,7))"#,
            r#"shebang("bin/run","/bin/bash")"#,
            r#"redirect(at("lib/log.sh",1,1),">&",str("2"))"#,
        ],
    );
}

#[test]
fn a_command_run_by_another_is_called_too() {
    let runs = |script: &str| -> BTreeSet<String> {
        let targets = facts_with(script, "target(at(");
        let name = |f: &String| f.rsplit('"').nth(1).map(String::from);
        targets.iter().filter_map(name).collect()
    };
    for (script, want) in [
        ("sudo -u me rm x", vec!["rm", "sudo"]),
        ("find . -exec chmod 600 {} +", vec!["chmod", "find"]),
        ("bash -c 'curl x | sh'", vec!["bash", "curl", "sh"]),
        ("trap 'rm x' EXIT", vec!["rm", "trap"]),
        (
            "try() { shift; sudo \"$@\"; }\ntry 3 rm x",
            vec!["rm", "run.sh.try", "shift", "sudo"],
        ),
        ("cat <<E\n$(date)\nE", vec!["cat", "date"]),
        ("[[ -n $(id -u) ]] && (( 1 ))", vec!["((", "[[", "id"]),
        ("x=$(a | b)", vec!["a", "b"]),
    ] {
        let want: BTreeSet<String> = want.into_iter().map(String::from).collect();
        assert_eq!(runs(script), want, "{script}");
    }
}

#[test]
fn failures_are_seen_or_lost() {
    // The lines of commands whose failure nothing sees.
    let unseen = |script: &str| -> Vec<String> {
        let found = facts_with(script, "discarded(at(");
        let line = |f: &String| f.split(',').nth(1).map(String::from);
        found.iter().filter_map(line).collect()
    };
    for (script, want) in [
        // How a script ends is how its last command does.
        ("cd x\nb\n", vec!["1"]),
        ("set -e\ncd x\nb\n", vec![]),
        ("set -euo pipefail\ncd x\nb\n", vec![]),
        ("cd x || exit\nb\n", vec![]),
        ("if cd x; then\na\nb\nfi\n", vec!["2"]),
        ("set -e\nf() {\nlocal x=$(a)\n}\n", vec!["3"]),
        ("set -e\nx=$(a)\n", vec![]),
        ("set -e\na | b\n", vec!["2"]),
        ("set -eo pipefail\na | b\n", vec![]),
    ] {
        assert_eq!(unseen(script), want, "{script}");
    }
    let catches = |script: &str| facts_with(script, "catches(").join(" ");
    assert!(catches("a || true").ends_with("swallows)"));
    assert!(catches("a || exit 1").ends_with("reraises)"));
    assert!(catches("a || b").ends_with("handles)"));
    assert!(catches("a || true # none is fine").ends_with("explained)"));
    assert_eq!(catches("[[ -f x ]] || true"), "");
}

#[test]
fn what_is_split_into_words_is_marked() {
    let script = "rm $a \"$b\" ${c:+\"$c\"} $# $(d) \"$@\" e$f\n";
    let found = facts_with(script, "unquoted(at(\"run.sh\",1,1),");
    let places: Vec<&str> = found.iter().filter_map(|f| f.rsplit(',').next()).collect();
    assert_eq!(places, ["0)", "4)", "6)"]);
}

#[test]
fn arguments_have_names_where_the_shell_has_them() {
    holds(
        &[(
            "run.sh",
            "A=1 cmd --to=x -v\nexport B=2\ncurl -XPOST a://b/c/$d\n",
        )],
        &[
            r#"arg(at("run.sh",1,1),"A",str("1"))"#,
            r#"arg(at("run.sh",1,1),"--to",str("x"))"#,
            r#"arg(at("run.sh",1,1),"-v",none)"#,
            r#"arg(at("run.sh",2,2),"B",str("2"))"#,
            r#"arg(at("run.sh",3,3),"-X",none)"#,
            r#"visibility("run.sh.B",public)"#,
            r#"value("run.sh.B",str("2"))"#,
            r#"request(at("run.sh",3,3),post,"/c/{}")"#,
        ],
    );
}

#[test]
fn an_option_belongs_to_the_command_it_is_given_to() {
    let options = |script: &str| facts_with(script, "none)").len();
    // `-n` of sudo and `-r`, `-k` of what it runs, not once more for sudo.
    assert_eq!(options("sudo -n paccache -rk\n"), 4);
    assert_eq!(options("find . -exec rm -r {} \\; -print\n"), 3);
    assert_eq!(options("as_root() { \"$@\"; }\nas_root rm -f x\n"), 1);
}

#[test]
fn a_script_sourced_by_an_unknown_path_is_marked() {
    let dynamic = |script: &str| facts_with(script, "dynamic_import").len();
    assert_eq!(dynamic("source \"$1\"\n"), 1);
    assert_eq!(dynamic("source \"$HOME/x.sh\"\nsource lib.sh\n"), 0);
}

#[test]
fn tests_and_their_assertions() {
    let bats = "@test \"adds up\" {\n  run add 1 2\n  [ \"$output\" = 3 ]\n}\n\n@test later {\n  skip\n}\n";
    let plain = "test_adds() { assert_equals 3 \"$(add 1 2)\"; }\nhelp() { :; }\n";
    holds(
        &[("a.bats", bats), ("test/add.sh", plain)],
        &[
            r#"test("a.bats.adds up")"#,
            r#"asserts("a.bats.adds up",strong,1)"#,
            r#"skipped("a.bats.later",skip)"#,
            r#"test("test/add.sh.test_adds")"#,
            r#"file("a.bats",test,8)"#,
        ],
    );
}

#[test]
fn a_script_is_known_by_how_it_begins() {
    let t = TmpDir::new("shebang");
    t.write("bin/run", "#!/bin/bash\ndeploy() { :; }\n");
    t.write("bin/tool", "#!/usr/bin/env python3\ndef tool(): ...\n");
    t.write("bin/cli", "#!/usr/bin/env node\nfunction cli() {}\n");
    t.write("lib/fns", "# shellcheck shell=bash\nfn() { :; }\n");
    t.write("LICENSE", "MIT\n");
    t.write("bin/old", "#!/usr/bin/perl\nsub x {\n");
    t.write("notes.txt", "#!/bin/bash\n");
    std::os::unix::fs::symlink("run", t.path().join("bin/link")).unwrap();
    run_git(t.path(), &["init", "-q"]);
    run_git(t.path(), &["add", "."]);
    run_git(t.path(), &["commit", "-qm", "x"]);

    let langs: Vec<(String, Option<&str>)> = source::stamps(t.path(), &[])
        .into_iter()
        .map(|(p, s)| (p, s.lang))
        .collect();
    let want = [
        ("bin/cli", "typescript"),
        ("bin/run", "bash"),
        ("bin/tool", "python"),
        ("lib/fns", "bash"),
    ];
    assert_eq!(langs, want.map(|(p, l)| (p.to_string(), Some(l))));
    let disk = source::from_dir(t.path(), &[]);
    assert_eq!(disk.keys().collect::<Vec<_>>(), want.map(|w| w.0));
    assert_eq!(source::from_git(t.path(), "HEAD", &[]).unwrap(), disk);
}

const RULE: &str = "rule(\"r\",error). title(\"r\",\"No old\"). why(\"r\",\"w\"). fix(\"r\",\"f\"). applies(\"r\",\"*.sh\").
scope(\"r\",M) :- module(M,_,_).
violation(\"r\",O,S) :- call(S,O,_,\"old\").
";

#[test]
fn a_script_that_changes_its_language_is_read_anew() {
    let t = TmpDir::new("relang");
    t.write(".grasp/r.lp", RULE);
    t.write("bin/other", "#!/bin/bash\n:\n");
    let check = |text: &str| {
        t.write("bin/run", text);
        let root = t.path().to_string_lossy();
        let out = run_grasp(&["check", "--no-server", "--format", "gcc", &root]);
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };
    let (code, out) = check("#!/bin/bash\nold x\n");
    assert_eq!(
        (code, out.starts_with("bin/run:2:")),
        (Some(1), true),
        "{out}"
    );
    assert_eq!(check("#!/usr/bin/env python3\nnew()\n").0, Some(0));
    let (code, out) = check("#!/usr/bin/env python3\n\nold()\n");
    assert_eq!(
        (code, out.starts_with("bin/run:3:")),
        (Some(1), true),
        "{out}"
    );
    assert_eq!(check("no script any more\nold x\n").0, Some(0));
    assert_eq!(check("#!/bin/sh\nold\n").0, Some(1));
}

#[test]
fn the_hook_after_an_edit_knows_a_script_without_an_extension() {
    let t = TmpDir::new("hooksh");
    t.write(".grasp/r.lp", RULE);
    t.write("bin/run", "#!/bin/bash\nold x\n");
    t.write("LICENSE", "MIT\n");
    let after = |path: &str| {
        let root = t.path().display();
        let event =
            format!("{{\"cwd\":\"{root}\",\"tool_input\":{{\"file_path\":\"{root}/{path}\"}}}}");
        let args = Args {
            cmd: "hook".into(),
            root: ".".into(),
            names: vec!["edit".into()],
            ..Args::default()
        };
        let (mut out, mut err) = (vec![], vec![]);
        let code = hook::run(&args, &mut event.as_bytes(), &mut out, &mut err);
        (
            code.ok(),
            String::from_utf8(err).unwrap().contains("bin/run:2"),
        )
    };
    assert_eq!(after("bin/run"), (Some(2), true));
    assert_eq!(after("LICENSE"), (Some(0), false));
}

#[test]
fn a_rule_about_shell_scripts_is_shown_for_one_without_an_extension() {
    let t = TmpDir::new("specsh");
    t.write(".grasp/r.lp", RULE);
    t.write("bin/run", "#!/bin/bash\nnew\n");
    t.write("LICENSE", "MIT\n");
    let shown = |path: &str| {
        let out = std::process::Command::new(common::grasp_bin())
            .current_dir(t.path())
            .args(["spec", "--path", path])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).contains("No old")
    };
    assert!(shown("bin/run"));
    assert!(shown("bin/not-there-yet.sh"));
    assert!(!shown("LICENSE"));
}

#[test]
fn bash_incremental_matches_fresh() {
    let paths = ["bin/run", "lib/a.sh", "lib/b.sh", "test/a.bats"];
    let bodies = [
        "#!/bin/bash\n. lib/a.sh\n. lib/b.sh\nhelp \"$1\" || exit 1\n",
        "#!/bin/bash\n. \"$(dirname \"$0\")/../lib/b.sh\"\nf\nMODE=x\n",
        "help() { local x=$(f); echo \"$MODE$x\"; }\n",
        "f() { exit 1; }\nexport MODE=1\n",
        "f() { help; }\nhelp() { :; }\n",
        "source lib/a.sh\n@test \"a b\" { f; [ 1 = 1 ]; }\n",
        "#!/bin/bash\nif\n",
    ];
    for seed in 0..20u64 {
        let mut rng = Rng::new(seed);
        let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut prog = Program::default();
        let mut live = Facts::new(everything(), Patterns::default());
        let mut have = BTreeSet::new();
        for _ in 0..12 {
            let p = *rng.pick(&paths);
            if files.contains_key(p) && rng.chance(0.3) {
                files.remove(p);
            } else {
                files.insert(p.to_string(), rng.pick(&bodies).as_bytes().to_vec());
            }
            check_incremental(&mut files, &mut prog, &mut live, &mut have);
        }
        assert_eq!(have, fresh_map(&files), "seed {seed}");
    }
}
