//! Where a command works. Rules name files and modules from the directory that `.grasp/` is in, so
//! run anywhere inside a project a command is about all of it, as git's are.

use crate::cli::{Failure, find_rules};
use crate::hook;
use crate::options::Args;
use crate::source;
use std::path::{Component, Path, PathBuf};

/// Commands about the project that they are run in. The others make rules, or take a file.
const INSIDE: [&str; 15] = [
    "baseline", "check", "explain", "facts", "history", "learn", "lint", "lock", "mcp", "query",
    "rule", "rules", "serve", "spec", "test",
];
/// Commands whose argument is no directory.
const TAKES_FILE: [&str; 2] = ["osv", "scip"];

/// Settle what `a` leaves to where it is run: the root, the revision to compare with, and the
/// file it is about.
pub fn settle(a: &mut Args) -> Result<(), Failure> {
    let here = a.root == Path::new(".");
    if TAKES_FILE.contains(&&*a.cmd) {
        return Ok(());
    }
    if !a.root.is_dir() {
        let root = a.root.display();
        let e = match a.root.exists() {
            true => format!("{root} is a file, and grasp {} takes a directory", a.cmd),
            false => format!("there is no directory {root}"),
        };
        let hint = ["spec", "facts", "query"].contains(&&*a.cmd) && a.root.is_file();
        let hint = hint.then(|| format!(": say --path {root}"));
        return Err(Failure::Usage(e + &hint.unwrap_or_default()));
    }
    if here && a.rules.is_none() && INSIDE.contains(&&*a.cmd) {
        let rules = find_rules(&a.root);
        let project = rules.as_deref().and_then(Path::parent);
        let project = project.filter(|p| std::fs::canonicalize(".").ok().as_deref() != Some(*p));
        if let Some(p) = project {
            a.root = p.to_path_buf();
        }
    }
    a.base = match a.base.take() {
        Some(rev) if rev == "auto" => hook::base(&a.root, a.rules.as_deref()),
        // Before the first commit there is nothing to compare with.
        Some(rev) if rev == "HEAD" && unborn(&a.root) => None,
        rev => rev,
    };
    if let Some(path) = &a.path {
        a.path = Some(within(&a.root, path, !here).map_err(Failure::Usage)?);
    }
    Ok(())
}

/// Whether `root` is in a repository without a commit.
fn unborn(root: &Path) -> bool {
    let git = |args: &[&str]| source::git(root, args).is_ok();
    git(&["rev-parse", "--git-dir"]) && !git(&["rev-parse", "--verify", "--quiet", "HEAD"])
}

/// `path` without `.` and `..`, as far as names alone tell.
fn plain(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => drop(out.pop()),
            part => out.push(part),
        }
    }
    out
}

/// `path` as its real directory has it: that may be behind a link, while the root is not.
fn real(path: &Path) -> Option<PathBuf> {
    let there = path.ancestors().find(|p| p.exists())?;
    let rest = path.strip_prefix(there).ok()?;
    Some(std::fs::canonicalize(there).ok()?.join(rest))
}

/// `path` as rules name it, from `root`. It is written from there or from where grasp runs, and
/// if both could be meant, `of_root` says which. It need not exist: an agent asks before it writes.
pub fn within(root: &Path, path: &str, of_root: bool) -> Result<String, String> {
    let top = std::fs::canonicalize(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let here = std::env::current_dir().unwrap_or_else(|_| top.clone());
    let mut from = [here, top.clone()];
    if of_root {
        from.reverse();
    }
    // An absolute path stays as it is.
    let named = from.map(|dir| plain(&dir.join(path)));
    let inside = |p: &PathBuf| {
        // A link to a file is read by its own name, and a link to a directory is not followed.
        let dir = p.parent().filter(|_| p.is_file()).and_then(real);
        let read = dir.zip(p.file_name()).map(|(dir, name)| dir.join(name));
        let all = [read, real(p), Some(p.clone())];
        let mut found = all
            .iter()
            .flatten()
            .filter_map(|p| p.strip_prefix(&top).ok());
        found.next().map(|p| p.to_string_lossy().into_owned())
    };
    let there = named.iter().filter(|p| p.exists()).find_map(inside);
    let found = there.or_else(|| named.iter().find_map(inside));
    found.ok_or_else(|| format!("{path} is not in {}", top.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_named_from_the_root_however_it_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.py"), "").unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        let name = |path: &str| within(&root, path, true);
        for path in ["src/a.py", "./src/a.py", "src/../src/./a.py", "src//a.py"] {
            assert_eq!(name(path).as_deref(), Ok("src/a.py"), "{path}");
        }
        for dir in [&root, &link] {
            let path = dir.join("src/a.py");
            assert_eq!(name(&path.to_string_lossy()).as_deref(), Ok("src/a.py"));
            let new = dir.join("src/new/b.py");
            assert_eq!(name(&new.to_string_lossy()).as_deref(), Ok("src/new/b.py"));
        }
        std::os::unix::fs::symlink(root.join("src"), root.join("alias")).unwrap();
        std::os::unix::fs::symlink(root.join("src/a.py"), root.join("src/b.py")).unwrap();
        for (path, is) in [
            ("alias/a.py", "src/a.py"),
            ("alias/b.py", "src/b.py"),
            ("alias/new.py", "src/new.py"),
            ("alias", "src"),
        ] {
            assert_eq!(name(path).as_deref(), Ok(is), "{path}");
        }
        assert_eq!(name("new.py").as_deref(), Ok("new.py"));
        assert!(name("/etc/hosts").is_err());
        assert!(name("../other/a.py").is_err());
    }
}
