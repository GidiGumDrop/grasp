//! The Claude Code plugin in `plugin/`: what its scripts say to the agent, with grasp and without.

mod common;

use common::{TmpDir, grasp_bin, repo_root, run_git};
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const FINE: &str = "def size(text):\n    return len(text)\n";
const BROKEN: &str = "def size(text):\n    return eval(text)\n";

/// Where the plugin finds grasp.
#[derive(Clone, Copy)]
enum Grasp {
    OnPath,
    /// Where the installer puts it, on a machine whose PATH does not have that.
    Installed,
    Missing,
}

/// A project, and the home of whoever works on it.
struct Session {
    project: TmpDir,
    home: TmpDir,
}

impl Session {
    fn new(name: &str) -> Self {
        let project = TmpDir::new(name);
        project.write("app/size.py", FINE);
        run_git(project.path(), &["init", "-q", "-b", "main"]);
        run_git(project.path(), &["add", "-A"]);
        run_git(project.path(), &["commit", "-qm", "Start"]);
        let home = TmpDir::new("home");
        for dir in ["on-path", "installed/.local/bin", "missing"] {
            std::fs::create_dir_all(home.path().join(dir)).unwrap();
        }
        symlink(grasp_bin(), home.path().join("on-path/grasp")).unwrap();
        symlink(grasp_bin(), home.path().join("installed/.local/bin/grasp")).unwrap();
        Session { project, home }
    }

    fn with_rules(name: &str) -> Self {
        let s = Session::new(name);
        let out = s.command(Grasp::OnPath, "grasp").arg("init").output();
        assert!(out.unwrap().status.success());
        s
    }

    fn command(&self, grasp: Grasp, program: &str) -> Command {
        let home = self.home.path();
        let (path, home) = match grasp {
            Grasp::OnPath => (home.join("on-path"), home.join("missing")),
            Grasp::Installed => (home.join("missing"), home.join("installed")),
            Grasp::Missing => (home.join("missing"), home.join("missing")),
        };
        let mut c = Command::new(program);
        c.current_dir(self.project.path())
            .env("PATH", format!("{}:/usr/bin:/bin", path.display()))
            .env("HOME", home)
            .env_remove("CLAUDE_PROJECT_DIR")
            .env("GRASP_CACHE_DIR", env!("CARGO_TARGET_TMPDIR"));
        c
    }

    /// Run a script of the plugin after an edit of `file`. What it says, and its exit code.
    fn run(&self, grasp: Grasp, script: &str, file: &str) -> (String, i32) {
        let root = self.project.path().display();
        let input = format!(
            "{{\"cwd\":\"{root}\",\"tool_input\":{{\"file_path\":\"{root}/{file}\",\
             \"content\":\"see \\\"file_path\\\":\\\".grasp/baseline.lp\\\"\"}}}}"
        );
        let mut child = self
            .command(grasp, "/bin/sh")
            .arg(plugin().join("scripts").join(script))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A script that has nothing to do leaves its input unread.
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        let out = child.wait_with_output().unwrap();
        let said = [out.stdout, out.stderr].concat();
        (String::from_utf8(said).unwrap(), out.status.code().unwrap())
    }
}

fn plugin() -> PathBuf {
    repo_root().join("plugin")
}

#[test]
fn a_project_without_rules_hears_nothing() {
    let s = Session::new("plain");
    s.project.write("app/size.py", BROKEN);
    for script in [
        "session-start.sh",
        "keep-baseline.sh",
        "after-edit.sh",
        "before-stop.sh",
    ] {
        for grasp in [Grasp::OnPath, Grasp::Missing] {
            let quiet = (String::new(), 0);
            assert_eq!(s.run(grasp, script, "app/size.py"), quiet, "{script}");
        }
    }
}

#[test]
fn a_broken_rule_is_reported_wherever_grasp_is() {
    let s = Session::with_rules("broken");
    for grasp in [Grasp::OnPath, Grasp::Installed] {
        s.project.write("app/size.py", FINE);
        for script in ["after-edit.sh", "before-stop.sh"] {
            let quiet = (String::new(), 0);
            assert_eq!(s.run(grasp, script, "app/size.py"), quiet, "{script}");
        }
        s.project.write("app/size.py", BROKEN);
        for script in ["after-edit.sh", "before-stop.sh"] {
            let (said, code) = s.run(grasp, script, "app/size.py");
            assert!(said.contains("app/size.py:2"), "{script}: {said}");
            assert_eq!(code, 2, "{script}");
        }
    }
}

#[test]
fn a_project_with_rules_hears_that_grasp_is_missing() {
    let s = Session::with_rules("missing");
    s.project.write("app/size.py", BROKEN);
    let (said, code) = s.run(Grasp::Missing, "session-start.sh", "");
    assert!(said.contains("/grasp:setup"), "{said}");
    assert_eq!(code, 0);
    // Once is enough.
    let quiet = (String::new(), 0);
    assert_eq!(s.run(Grasp::Missing, "after-edit.sh", "app/size.py"), quiet);
}

#[test]
fn the_agent_is_told_how_to_read_the_rules() {
    let s = Session::with_rules("told");
    let (said, _) = s.run(Grasp::OnPath, "session-start.sh", "");
    assert!(said.contains("grasp spec --path FILE"), "{said}");
    assert!(!said.contains("not on the PATH"), "{said}");
    let (said, _) = s.run(Grasp::Installed, "session-start.sh", "");
    assert!(said.contains("Run it as ~/.local/bin/grasp"), "{said}");
}

#[test]
fn a_session_that_starts_below_the_rules_hears_of_them() {
    let s = Session::with_rules("below");
    let out = s
        .command(Grasp::OnPath, "/bin/sh")
        .arg(plugin().join("scripts/session-start.sh"))
        .env("CLAUDE_PROJECT_DIR", s.project.path().join("app"))
        .output()
        .unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(said.contains("grasp spec --path FILE"), "{said}");
}

#[test]
fn a_connected_project_is_not_checked_twice() {
    let s = Session::with_rules("connected");
    let mut connect = s.command(Grasp::OnPath, "grasp");
    assert!(
        connect
            .args(["connect", "claude"])
            .status()
            .unwrap()
            .success()
    );
    s.project.write("app/size.py", BROKEN);
    let quiet = (String::new(), 0);
    for script in ["session-start.sh", "after-edit.sh", "before-stop.sh"] {
        assert_eq!(
            s.run(Grasp::OnPath, script, "app/size.py"),
            quiet,
            "{script}"
        );
    }
}

#[test]
fn the_baseline_is_not_for_the_agent_to_edit() {
    let s = Session::with_rules("baseline");
    let (said, code) = s.run(Grasp::OnPath, "keep-baseline.sh", ".grasp/baseline.lp");
    assert!(said.contains("a human decides"), "{said}");
    assert_eq!(code, 2);
    for other in [
        ".grasp/settings.lp",
        "docs/baseline.lp",
        "x.grasp/baseline.lp",
    ] {
        let quiet = (String::new(), 0);
        assert_eq!(s.run(Grasp::OnPath, "keep-baseline.sh", other), quiet);
    }
}

#[test]
fn the_plugin_carries_the_current_guides() {
    for (guide, copy) in [
        ("FACTS.md", "FACTS.md"),
        ("docs/cookbook.md", "cookbook.md"),
    ] {
        let read = |path: &str| std::fs::read_to_string(repo_root().join(path)).unwrap();
        let carried = read(&format!("plugin/skills/rule/{copy}"));
        assert!(
            read(guide) == carried,
            "copy {guide} to plugin/skills/rule/{copy}"
        );
    }
}

/// Anthropic's directory lists a plugin with hooks or scripts only for organizations it has verified.
#[test]
fn the_directory_plugin_is_only_skills() {
    let mut files = Vec::new();
    let root = repo_root().join("plugin-directory");
    let mut folders = vec![root.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let file = path.strip_prefix(&root).unwrap();
                files.push(file.to_str().unwrap().to_owned());
            }
        }
    }
    files.sort();
    let expected = [
        ".claude-plugin/icon.png",
        ".claude-plugin/plugin.json",
        "LICENSE",
        "README.md",
        "skills/check/SKILL.md",
        "skills/rule/SKILL.md",
        "skills/setup/SKILL.md",
    ];
    assert_eq!(files, expected);
    // The rule skills differ only in what they say about writing a rule by hand.
    let shared = |plugin: &str| {
        let path = repo_root().join(plugin).join("skills/rule/SKILL.md");
        let skill = std::fs::read_to_string(path).unwrap();
        let (before, by_hand) = skill.split_once("**Otherwise write it by hand.**").unwrap();
        let (_, after) = by_hand.split_once("5. **Test it.**").unwrap();
        (before.to_owned(), after.to_owned())
    };
    assert_eq!(shared("plugin"), shared("plugin-directory"));
}
