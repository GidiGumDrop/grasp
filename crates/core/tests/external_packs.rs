//! `grasp pack`: rules from directories and Git repositories, pinned, updated, and kept out when
//! they are not what they should be.

mod common;

use common::{TmpDir, run_git, run_grasp};
use std::collections::BTreeMap;
use std::path::Path;

/// Rules that find calls of `word`.
fn rules(word: &str) -> String {
    format!(
        "rule(\"calls-none\", error).\ntitle(\"calls-none\", \"No {word}\").\n\
         why(\"calls-none\", \"W\").\nfix(\"calls-none\", \"F\").\napplies(\"calls-none\", \"*.py\").\n\
         calls_bad(S) :- call(S, _, _, \"{word}\").\n\
         scope(\"calls-none\", M) :- module(M, _, _).\n\
         violation(\"calls-none\", S, S) :- calls_bad(S).\n"
    )
}

/// The pack `calls` below `dir`, as `version` has it.
fn pack(t: &TmpDir, dir: &str, version: &str, word: &str) {
    let manifest = format!(
        "{{\"format\": 1, \"name\": \"calls\", \"version\": \"{version}\", \"summary\": \"S\",\n\
         \"license\": \"MIT\", \"languages\": [\"python\"], \"grasp\": \">=0.1.0\"}}\n"
    );
    t.write(&format!("{dir}/grasp-pack.json"), &manifest);
    t.write(&format!("{dir}/calls.lp"), &rules(word));
    t.write(&format!("{dir}/README.md"), "What it is for.\n");
    let examples = format!("{dir}/fixtures/calls-none");
    t.write(&format!("{examples}/bad-a/a.py"), &format!("{word}()\n"));
    t.write(&format!("{examples}/good-a/a.py"), "fine()\n");
}

/// A project with one rule of its own.
fn project(name: &str) -> TmpDir {
    let t = TmpDir::new(name);
    t.write("app.py", "danger()\n");
    t.write(".grasp/own.lp", &rules("own").replace("calls", "own"));
    t.write(".grasp/fixtures/own-none/bad-a/a.py", "own()\n");
    t.write(".grasp/fixtures/own-none/good-a/a.py", "fine()\n");
    t
}

/// Run `grasp` for the project and expect this exit code.
fn grasp(t: &TmpDir, args: &[&str], code: i32) -> String {
    let dir = t.path().join(".grasp");
    let out = run_grasp(&[args, &["--rules", dir.to_str().unwrap()]].concat());
    let said = [out.stdout, out.stderr].map(|b| String::from_utf8_lossy(&b).into_owned());
    let said = said.concat();
    assert_eq!(out.status.code(), Some(code), "{args:?}\n{said}");
    said
}

/// Every file below `dir`, with what is in it.
fn files(dir: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let path = e.path();
        if path.is_dir() {
            out.extend(files(&path));
        } else {
            let text = std::fs::read_to_string(&path).unwrap();
            out.insert(path.to_string_lossy().into_owned(), text);
        }
    }
    out
}

fn read(t: &TmpDir, path: &str) -> String {
    std::fs::read_to_string(t.path().join(path)).unwrap()
}

/// A repository with version 1.0.0 of the pack, tagged v1, and its address.
fn repository(name: &str) -> (TmpDir, String) {
    let t = TmpDir::new(name);
    run_git(t.path(), &["init", "-q", "-b", "main"]);
    pack(&t, "rules/calls", "1.0.0", "danger");
    t.write("setup.py", "raise SystemExit\n");
    save(&t, "v1");
    let url = format!("file://{}", t.path().display());
    (t, url)
}

/// Commit all there is, tag it, and say which commit that is.
fn save(t: &TmpDir, tag: &str) -> String {
    run_git(t.path(), &["add", "-A"]);
    run_git(t.path(), &["commit", "-q", "-m", tag]);
    run_git(t.path(), &["tag", tag]);
    let out = run_git(t.path(), &["rev-parse", "HEAD"]);
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn a_directory_is_added_and_its_rules_apply() {
    let t = project("pack-local");
    pack(&t, "shared/calls", "1.0.0", "danger");
    t.write("shared/calls/tool.sh", "exit 1\n");
    let from = t.path().join("shared/calls");
    let said = grasp(&t, &["pack", "add", from.to_str().unwrap()], 0);
    assert!(said.contains("Added calls 1.0.0: 1 rule in"), "{said}");
    assert!(!t.path().join(".grasp/packs/calls/tool.sh").exists());
    assert_eq!(read(&t, ".grasp/packs/calls/calls.lp"), rules("danger"));

    let tests = grasp(&t, &["test"], 0);
    assert!(tests.contains("4 examples for 2 rules"), "{tests}");
    let root = t.path().to_str().unwrap();
    let found = grasp(&t, &["check", root, "--no-server"], 1);
    assert!(found.contains("error[calls-none]"), "{found}");

    let again = grasp(&t, &["pack", "add", from.to_str().unwrap()], 2);
    assert!(again.contains("calls is there already"), "{again}");
    let same = grasp(&t, &["pack", "update"], 0);
    assert!(same.contains("calls 1.0.0 is up to date"), "{same}");
}

#[test]
fn a_repository_is_pinned_to_a_commit() {
    let ((repo, url), t) = (repository("pack-git"), project("pack-pinned"));
    let first = String::from_utf8(run_git(repo.path(), &["rev-parse", "v1"]).stdout).unwrap();
    pack(&repo, "rules/calls", "1.1.0", "danger");
    t.write("app.py", "danger()\nworse()\n");
    pack(&repo, "rules/calls", "1.1.0", "worse");
    let second = save(&repo, "v2");

    let add = ["pack", "add", &url, "--dir", "rules/calls", "--rev", "v1"];
    grasp(&t, &add, 0);
    let lock = read(&t, ".grasp/packs.lock.json");
    let commit = |c: &str| format!("\"commit\": \"{}\"", c.trim());
    assert!(lock.contains(&commit(&first)), "{lock}");
    assert!(lock.contains(&format!("\"git\": \"{url}\"")), "{lock}");
    let list = grasp(&t, &["pack", "list"], 0);
    assert!(list.contains(&format!("at {}", &first[..12])), "{list}");

    // A tag stays where it is, until another revision is asked for.
    grasp(&t, &["pack", "update", "calls"], 0);
    assert_eq!(read(&t, ".grasp/packs.lock.json"), lock);
    let said = grasp(&t, &["pack", "update", "calls", "--rev", &second], 0);
    assert!(said.contains("Updated calls 1.0.0 to 1.1.0"), "{said}");
    assert!(read(&t, ".grasp/packs.lock.json").contains(&commit(&second)));
    assert_eq!(read(&t, ".grasp/packs/calls/calls.lp"), rules("worse"));

    let gone = grasp(&t, &["pack", "update", "calls", "--rev", "v9"], 2);
    assert!(gone.contains("cannot fetch v9 from file://"), "{gone}");
    let gone = grasp(&t, &["pack", "update", "calls", "--dir", "nope"], 2);
    assert!(gone.contains("there is no nope in file://"), "{gone}");
}

#[test]
fn an_update_does_not_lose_what_was_edited() {
    let t = project("pack-edits");
    pack(&t, "up", "1.0.0", "danger");
    t.write("up/fixtures/calls-none/good-old/a.py", "old()\n");
    let from = t.path().join("up");
    grasp(&t, &["pack", "add", from.to_str().unwrap()], 0);

    // Edited here and the same as before there: it stays, and what else is new comes.
    t.write(".grasp/packs/calls/README.md", "Ours.\n");
    pack(&t, "up", "1.1.0", "danger");
    std::fs::remove_dir_all(from.join("fixtures/calls-none/good-old")).unwrap();
    let said = grasp(&t, &["pack", "update"], 0);
    assert!(said.contains("Updated calls 1.0.0 to 1.1.0"), "{said}");
    assert!(said.contains("kept your changes to packs/calls/README.md"));
    assert_eq!(read(&t, ".grasp/packs/calls/README.md"), "Ours.\n");
    let old = ".grasp/fixtures/calls-none/good-old";
    assert!(!t.path().join(old).exists());

    // Edited here and there: nothing at all is changed.
    let edited = format!("{}% ours\n", rules("danger"));
    t.write(".grasp/packs/calls/calls.lp", &edited);
    pack(&t, "up", "1.2.0", "worse");
    let before = files(&t.path().join(".grasp"));
    let said = grasp(&t, &["pack", "update"], 2);
    assert!(said.contains("calls was not changed"), "{said}");
    assert!(said.contains("  packs/calls/calls.lp"), "{said}");
    assert_eq!(files(&t.path().join(".grasp")), before);
    let list = grasp(&t, &["pack", "list"], 0);
    assert!(list.contains("edited here packs/calls/calls.lp"), "{list}");

    grasp(&t, &["pack", "update", "--force"], 0);
    assert_eq!(read(&t, ".grasp/packs/calls/calls.lp"), rules("worse"));
    assert!(!grasp(&t, &["pack", "list"], 0).contains("edited here"));
}

#[test]
fn a_file_that_is_there_already_is_not_overwritten() {
    let t = project("pack-there");
    pack(&t, "up", "1.0.0", "danger");
    t.write(".grasp/packs/calls/README.md", "Mine.\n");
    let from = t.path().join("up");
    let said = grasp(&t, &["pack", "add", from.to_str().unwrap()], 2);
    assert!(said.contains("  packs/calls/README.md"), "{said}");
    assert_eq!(read(&t, ".grasp/packs/calls/README.md"), "Mine.\n");
    assert!(!t.path().join(".grasp/packs.lock.json").exists());
}

#[test]
fn a_pack_that_does_not_hold_changes_nothing() {
    let t = project("pack-refused");
    let before = files(&t.path().join(".grasp"));
    let from = t.path().join("up");
    let refused = |says: &str| {
        let said = grasp(&t, &["pack", "add", from.to_str().unwrap()], 2);
        assert!(said.contains(says), "{said}");
        assert_eq!(files(&t.path().join(".grasp")), before);
        std::fs::remove_dir_all(&from).unwrap();
    };
    pack(&t, "up", "1.0.0", "danger");
    t.write("up/fixtures/calls-none/good-b/a.py", "danger()\n");
    refused("calls-none/good-b: expected good, got bad");

    pack(&t, "up", "1.0.0", "danger");
    let manifest = read(&t, "up/grasp-pack.json").replace("0.1.0", "99.0.0");
    t.write("up/grasp-pack.json", &manifest);
    refused("it is for grasp >=99.0.0");

    pack(&t, "up", "1.0.0", "danger");
    std::os::unix::fs::symlink("/etc/hostname", from.join("NOTICE")).unwrap();
    refused("NOTICE is a link");

    pack(&t, "up", "1.0.0", "danger");
    std::os::unix::fs::symlink("/etc", from.join("fixtures/calls-none/good-c")).unwrap();
    refused("good-c is a link");
}

#[test]
fn rules_that_are_there_keep_their_names() {
    let t = project("pack-names");
    pack(&t, "up", "1.0.0", "danger");
    let from = t.path().join("up");
    t.write(".grasp/more.lp", "calls_bad(S) :- call(S, _, _, \"x\").\n");
    let said = grasp(&t, &["pack", "add", from.to_str().unwrap()], 2);
    assert!(said.contains("more.lp defines `calls_bad/1`"), "{said}");
    t.write(".grasp/more.lp", &rules("x").replace("calls_bad", "x"));
    let said = grasp(&t, &["pack", "add", from.to_str().unwrap()], 2);
    assert!(said.contains("more.lp has a rule called `calls-none`"));
    assert!(!t.path().join(".grasp/packs").exists(), "{said}");
}

#[test]
fn links_in_a_repository_are_not_followed() {
    let ((repo, url), t) = (repository("pack-link"), project("pack-linked"));
    let link = repo.path().join("rules/calls/LICENSE");
    std::os::unix::fs::symlink("/etc/hostname", link).unwrap();
    save(&repo, "v2");
    let said = grasp(&t, &["pack", "add", &url, "--dir", "rules/calls"], 2);
    assert!(said.contains("LICENSE is a link"), "{said}");

    // Nor are those that would lead out of the rules directory.
    let out = TmpDir::new("pack-outside");
    std::os::unix::fs::symlink(out.path(), t.path().join(".grasp/packs")).unwrap();
    let add = ["pack", "add", &url, "--dir", "rules/calls", "--rev", "v1"];
    let said = grasp(&t, &add, 2);
    assert!(said.contains("packs is a link"), "{said}");
    assert!(files(out.path()).is_empty());
}

#[test]
fn an_address_cannot_start_a_program() {
    let t = project("pack-ext");
    let made = t.path().join("made");
    let address = format!("ext::sh -c touch% {}", made.display());
    for args in [
        ["pack", "add", &address].as_slice(),
        &["pack", "add", "http://example.com/a"],
        &["pack", "add", "https://me:secret@example.com/a"],
        &["pack", "add", "file:///a", "--rev", "--upload-pack=id"],
        &["pack", "add", "file:///a", "--dir", "../b"],
    ] {
        grasp(&t, args, 2);
    }
    assert!(!made.exists());
}

#[test]
fn a_catalog_says_which_pack_it_has_to_be() {
    let ((repo, url), t) = (repository("pack-listed"), project("pack-catalog"));
    let list = |version: &str, rev: &str, sum: &str| {
        let text = format!(
            "{{\"format\": 1, \"packs\": [{{\"name\": \"calls\", \"version\": \"{version}\",\n\
             \"summary\": \"Calls of danger\", \"languages\": [\"python\"], \"git\": \"{url}\",\n\
             \"dir\": \"rules/calls\", \"rev\": \"{rev}\", \"sha256\": \"{sum}\"}}]}}"
        );
        t.write("catalog.json", &text);
    };
    let catalog = t.path().join("catalog.json");
    let run = |args: &[&str], code| {
        let more = ["--catalog", catalog.to_str().unwrap()];
        grasp(&t, &[&["pack"], args, &more].concat(), code)
    };
    let head = || String::from_utf8(run_git(repo.path(), &["rev-parse", "HEAD"]).stdout).unwrap();
    // The checksum is what adding it by hand shows.
    let sum = |dir: &str| {
        let other = project("pack-sum");
        let from = repo.path().join(dir);
        let said = grasp(&other, &["pack", "add", from.to_str().unwrap()], 0);
        let sum = said.lines().find_map(|l| l.strip_prefix("sha256 "));
        sum.unwrap().to_string()
    };
    let (rev, old) = (head(), sum("rules/calls"));

    list("1.0.0", "main", &old);
    assert!(run(&["search"], 2).contains("`rev` has to be a whole commit"));
    list("1.0.0", rev.trim(), &"0".repeat(64));
    assert!(run(&["search", "DANGER"], 0).contains("Calls of danger"));
    assert!(run(&["search", "java"], 0).contains("No pack for that"));
    let said = run(&["add", "calls"], 2);
    assert!(said.contains("not the pack it should be"), "{said}");
    list("1.0.1", rev.trim(), &old);
    let said = run(&["add", "calls"], 2);
    assert!(said.contains("the catalog says calls 1.0.1"), "{said}");
    assert!(run(&["add", "nope"], 2).contains("there is no pack `nope`"));

    list("1.0.0", rev.trim(), &old);
    run(&["add", "calls"], 0);
    pack(&repo, "rules/calls", "1.1.0", "worse");
    save(&repo, "v2");
    assert!(run(&["update"], 0).contains("calls 1.0.0 is up to date"));
    list("1.1.0", head().trim(), &sum("rules/calls"));
    assert!(run(&["update"], 0).contains("Updated calls 1.0.0 to 1.1.0"));
}

#[test]
fn what_cannot_be_finished_is_undone() {
    use std::os::unix::fs::PermissionsExt;
    let t = project("pack-undone");
    pack(&t, "up", "1.0.0", "danger");
    let packs = t.path().join(".grasp/packs");
    std::fs::create_dir(&packs).unwrap();
    let mode = |m: u32| std::fs::set_permissions(&packs, PermissionsExt::from_mode(m)).unwrap();
    let before = files(&t.path().join(".grasp"));
    mode(0o555);
    // Permissions do not stop root.
    let free = std::fs::write(packs.join("probe"), "").is_ok();
    let from = t.path().join("up");
    let said = match free {
        true => "Nothing was changed".to_string(),
        false => grasp(&t, &["pack", "add", from.to_str().unwrap()], 2),
    };
    mode(0o755);
    let _ = std::fs::remove_file(packs.join("probe"));
    assert!(said.contains("Nothing was changed"), "{said}");
    assert_eq!(files(&t.path().join(".grasp")), before);
}

#[test]
fn options_are_for_what_they_fit() {
    let t = project("pack-usage");
    for (args, says) in [
        (&["pack", "remove"][..], "not `remove`"),
        (&["pack", "add"], "takes one pack"),
        (&["pack", "list", "x"], "what is `x`?"),
        (&["pack", "list", "--rev", "x"], "for grasp pack add"),
        (&["pack", "add", "./x", "--rev", "x"], "with a Git address"),
        (&["pack", "update", "--rev", "x"], "name it"),
        (&["pack", "update", "x"], "there is no pack `x` here"),
    ] {
        let said = grasp(&t, args, 2);
        assert!(said.contains(says), "{args:?}: {said}");
    }
    assert!(grasp(&t, &["pack"], 0).contains("No packs from elsewhere"));
    assert!(grasp(&t, &["pack", "update"], 0).contains("to update"));
}
