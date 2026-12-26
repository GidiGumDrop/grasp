//! Snapshots of a source tree: `(path, bytes)` for each source file, from the working tree or
//! from a git revision, and cheap stamps to tell which files changed.

use crate::glob::glob;
use crate::language::{HEAD, is_unnamed, language, named};
use crate::pipeline::threads;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};

/// Path -> content, sorted by path.
pub type Files = BTreeMap<String, Vec<u8>>;

/// Never source code of the project itself: environments, caches, and Cargo's build output.
/// Anything else is excluded by the rules: exclude("glob").
const SKIP: [&str; 6] = [
    ".venv",
    "venv",
    "node_modules",
    "__pycache__",
    ".git",
    "target",
];

/// What a file's name says of whether grasp reads it.
#[derive(Clone, Copy, PartialEq)]
enum Named {
    No,
    Yes,
    /// Only if it begins like a script.
    Maybe,
}

/// The one test of what is source, so the working tree and a git revision always agree.
fn by_name(path: &str, exclude: &[String]) -> Named {
    let is = match named(path).is_some() || crate::program::is_manifest(path) {
        true => Named::Yes,
        false if is_unnamed(path) => Named::Maybe,
        false => return Named::No,
    };
    let dirs: Vec<&str> = path.split('/').collect();
    let dirs = &dirs[..dirs.len() - 1];
    let out = dirs.iter().any(|d| SKIP.contains(d) || d.starts_with('.'))
        || exclude.iter().any(|g| glob(g, path));
    if out { Named::No } else { is }
}

/// Whether grasp reads the file at `path`, which begins with what `head` gives.
pub fn wanted(path: &str, exclude: &[String], head: impl FnOnce() -> Vec<u8>) -> bool {
    match by_name(path, exclude) {
        Named::No => false,
        Named::Yes => true,
        Named::Maybe => language(path, &head()).is_some(),
    }
}

/// How a file begins. Nothing when it cannot be read.
pub fn head(file: &Path) -> Vec<u8> {
    let mut out = vec![];
    if let Ok(f) = std::fs::File::open(file) {
        // What was read before an error is as good as a shorter file.
        let _ = f.take(HEAD as u64).read_to_end(&mut out);
    }
    out
}

/// Every file under `root` that may be source by its name, as (relative path, full path),
/// sorted as `os.walk` visits them.
fn walk(root: &Path, exclude: &[String]) -> Vec<(String, std::path::PathBuf)> {
    let mut out = vec![];
    let mut todo = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let (mut dirs, mut files) = (vec![], vec![]);
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(t) = e.file_type() else { continue };
            // As os.walk: a link to a directory is not followed, nor read as a file.
            if t.is_symlink() && e.path().is_dir() {
                continue;
            }
            if t.is_dir() {
                if !SKIP.contains(&name.as_str()) && !name.starts_with('.') {
                    dirs.push(name);
                }
            } else {
                files.push(name);
            }
        }
        files.sort();
        for f in files {
            let rel = format!("{prefix}{f}");
            if by_name(&rel, exclude) != Named::No {
                out.push((rel, dir.join(&f)));
            }
        }
        dirs.sort();
        for d in dirs.into_iter().rev() {
            todo.push((dir.join(&d), format!("{prefix}{d}/")));
        }
    }
    out
}

/// How a file begins that only that can make source. A link is not one: git has no content for it,
/// and what it leads to is read by its own name.
fn script_head(full: &Path) -> Vec<u8> {
    match std::fs::symlink_metadata(full) {
        Ok(m) if m.is_file() => head(full),
        _ => vec![],
    }
}

pub fn from_dir(root: &Path, exclude: &[String]) -> Files {
    walk(root, exclude)
        .into_iter()
        .filter(|(p, full)| wanted(p, &[], || script_head(full)))
        .filter_map(|(p, full)| Some((p, std::fs::read(full).ok()?)))
        .collect()
}

/// The rule files of a directory, as path relative to it -> text, in the order Python's
/// `sorted(rglob)` gives: by path components.
pub fn rule_files(dir: &Path) -> Result<Vec<(String, String)>, String> {
    type Found = Vec<(Vec<String>, PathBuf)>;
    fn walk(dir: &Path, rel: &[String], out: &mut Found) -> Result<(), String> {
        let entries = std::fs::read_dir(dir);
        let entries = entries.map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let mut parts = rel.to_vec();
            parts.push(name.clone());
            let Ok(ft) = e.file_type() else {
                continue;
            };
            let p = e.path();
            if ft.is_symlink() && name != "fixtures" && (name.ends_with(".lp") || p.is_dir()) {
                // Passing over it would leave its rules out without a word.
                let e = "is a symbolic link: rules are read only from where they are";
                return Err(format!("{} {e}", p.display()));
            } else if ft.is_dir() && name != "fixtures" {
                walk(&p, &parts, out)?;
            } else if ft.is_file() && name.ends_with(".lp") {
                out.push((parts, p));
            }
        }
        Ok(())
    }
    let mut found = vec![];
    walk(dir, &[], &mut found)?;
    found.retain(|(parts, _)| parts.last().is_some_and(|n| n != "baseline.lp"));
    found.sort();
    found
        .into_iter()
        .map(|(parts, p)| {
            std::fs::read_to_string(&p)
                .map(|t| (parts.join("/"), t))
                .map_err(|e| format!("{}: {e}", p.display()))
        })
        .collect()
}

/// What the file system says of a file: one with the same stamp is taken to be unchanged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamp {
    /// When its content was last modified, and when anything about it was.
    pub mtime: i64,
    pub ctime: i64,
    pub size: u64,
    pub inode: u64,
    /// None for a manifest.
    pub lang: Option<&'static str>,
}

pub fn stamps(root: &Path, exclude: &[String]) -> BTreeMap<String, Stamp> {
    use std::os::unix::fs::MetadataExt;
    let stamp = |path: &str, full: &Path| {
        let lang = match named(path) {
            None if !crate::program::is_manifest(path) => Some(language(path, &script_head(full))?),
            lang => lang,
        };
        let m = std::fs::metadata(full).ok()?;
        let ns = |s: i64, n: i64| s * 1_000_000_000 + n;
        Some(Stamp {
            mtime: ns(m.mtime(), m.mtime_nsec()),
            ctime: ns(m.ctime(), m.ctime_nsec()),
            size: m.size(),
            inode: m.ino(),
            lang,
        })
    };
    let mut files = walk(root, exclude);
    let share = files.len().div_ceil(threads(files.len())).max(1);
    let mut out = BTreeMap::new();
    std::thread::scope(|s| {
        let parts = files.chunks_mut(share).map(|part| {
            s.spawn(move || {
                let each = part.iter_mut().map(|(p, full)| {
                    let stamp = stamp(p, full)?;
                    Some((std::mem::take(p), stamp))
                });
                each.flatten().collect::<Vec<_>>()
            })
        });
        for part in parts.collect::<Vec<_>>() {
            out.extend(part.join().expect("reading a stamp does not fail"));
        }
    });
    out
}

/// A source file's content: nothing when it is gone since the files were listed. One that is there
/// and cannot be read is an error, as what is in it would count as checked.
pub fn read(root: &Path, path: &str) -> Result<Vec<u8>, String> {
    match std::fs::read(root.join(path)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            let how = "leave it out with exclude(\"..\"). in the rules if it is not yours to read";
            Err(format!("cannot read {path}: {e}\n{how}"))
        }
        done => Ok(done.unwrap_or_default()),
    }
}

/// What a git command prints.
pub fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

/// A source file in a git tree.
pub struct Blob {
    pub path: String,
    /// What git calls its content.
    pub name: Vec<u8>,
    /// None for a manifest.
    pub lang: Option<&'static str>,
}

/// Where a link at `path` to `target` leads, below the root. None when it leaves that.
fn linked(path: &str, target: &str) -> Option<String> {
    let mut at: Vec<&str> = path.split('/').collect();
    at.pop();
    for part in target.split('/') {
        match part {
            "" if at.is_empty() || target.starts_with('/') => return None,
            "" | "." => {}
            ".." => drop(at.pop()?),
            part => at.push(part),
        }
    }
    Some(at.join("/"))
}

/// Give each of `links` the content of the file it leads to, as reading it in a working tree
/// does. One that leads to no file of the tree is left out.
fn follow(
    root: &Path,
    links: Vec<Blob>,
    all: &BTreeMap<String, Object>,
) -> Result<Vec<Blob>, String> {
    if links.is_empty() {
        return Ok(vec![]);
    }
    let mut targets = Blobs::ask(root, all.values().filter(|o| o.link).map(|o| &o.name[..]))?;
    let mut leads = BTreeMap::new();
    for (path, _) in all.iter().filter(|(_, o)| o.link) {
        let target = targets.next()?;
        leads.insert(path, linked(path, &String::from_utf8_lossy(&target)));
    }
    let follow = |mut link: Blob| {
        // As many links in a row as Linux follows.
        for _ in 0..40 {
            let object = all.get(&link.path)?;
            if !object.link {
                link.name = object.name.clone();
                return Some(link);
            }
            link.path = leads.get(&link.path)?.clone()?;
        }
        None
    };
    let done = links.into_iter().filter_map(|link| {
        let path = link.path.clone();
        Some(Blob {
            path,
            ..follow(link)?
        })
    });
    Ok(done.collect())
}

/// What a git tree has at a path.
struct Object {
    name: Vec<u8>,
    link: bool,
}

/// The source files in the tree at `rev`, limited to `root` (which may be a subdirectory).
pub fn blobs(root: &Path, rev: &str, exclude: &[String]) -> Result<Vec<Blob>, String> {
    if rev.starts_with('-') {
        return Err(format!("`{rev}` is no revision"));
    }
    let listing = git(root, &["ls-tree", "-r", "-z", rev, "."])?;
    let mut all = BTreeMap::new();
    let (mut entries, mut maybe, mut links) = (vec![], vec![], vec![]);
    for e in listing.split(|&b| b == 0).filter(|e| !e.is_empty()) {
        let Some(tab) = e.iter().position(|&b| b == b'\t') else {
            continue;
        };
        let meta: Vec<&[u8]> = e[..tab].split(|&b| b == b' ').collect();
        let path = String::from_utf8_lossy(&e[tab + 1..]).into_owned();
        if meta.get(1) != Some(&&b"blob"[..]) {
            continue;
        }
        let (name, link) = (meta[2].to_vec(), meta[0] == b"120000");
        let blob = Blob {
            lang: named(&path),
            name: name.clone(),
            path: path.clone(),
        };
        all.insert(path, Object { name, link });
        match by_name(&blob.path, exclude) {
            Named::Yes if link => links.push(blob),
            Named::Yes => entries.push(blob),
            Named::Maybe if !link => maybe.push(blob),
            _ => {}
        }
    }
    entries.extend(follow(root, links, &all)?);
    if maybe.is_empty() {
        return Ok(entries);
    }
    let mut heads = Blobs::ask(root, maybe.iter().map(|b| &b.name[..]))?;
    for mut blob in maybe {
        blob.lang = language(&blob.path, &heads.head()?);
        if blob.lang.is_some() {
            entries.push(blob);
        }
    }
    Ok(entries)
}

/// The files of the tree at `rev`, as `blobs` lists them.
pub fn from_git(root: &Path, rev: &str, exclude: &[String]) -> Result<Files, String> {
    let entries = blobs(root, rev, exclude)?;
    if entries.is_empty() {
        return Ok(Files::new());
    }
    let mut contents = Blobs::ask(root, entries.iter().map(|b| &b.name[..]))?;
    let entries = entries.into_iter();
    entries.map(|b| Ok((b.path, contents.next()?))).collect()
}

/// A running `git cat-file --batch`.
pub(crate) struct Blobs {
    child: Child,
    out: BufReader<ChildStdout>,
}

impl Blobs {
    /// Ask for the blobs called `names`.
    pub fn ask<'n>(root: &Path, names: impl Iterator<Item = &'n [u8]>) -> Result<Blobs, String> {
        let mut child = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot run git: {e}"))?;
        let mut stdin = child.stdin.take().expect("stdin is piped");
        let out = BufReader::new(child.stdout.take().expect("stdout is piped"));
        let ask: Vec<u8> = names.flat_map(|n| [n, b"\n"].concat()).collect();
        // Written from another thread: git's output could otherwise fill its pipe first.
        std::thread::spawn(move || stdin.write_all(&ask));
        Ok(Blobs { child, out })
    }

    /// The next one asked for.
    pub fn next(&mut self) -> Result<Vec<u8>, String> {
        self.start(usize::MAX)
    }

    /// The start of the next one asked for.
    fn head(&mut self) -> Result<Vec<u8>, String> {
        self.start(HEAD)
    }

    /// As much as `most` of the next one asked for, passing over the rest.
    fn start(&mut self, most: usize) -> Result<Vec<u8>, String> {
        let short = |_| "git cat-file: short output".to_string();
        let mut header = String::new();
        self.out.read_line(&mut header).map_err(short)?;
        let size: usize = header
            .split_whitespace()
            .nth(2)
            .and_then(|s| s.parse().ok())
            .ok_or("git cat-file: bad header")?;
        let mut bytes = vec![0; size.min(most)];
        self.out.read_exact(&mut bytes).map_err(short)?;
        // With the line break after it.
        let rest = (size - bytes.len()) as u64 + 1;
        let passed = std::io::copy(&mut self.out.by_ref().take(rest), &mut std::io::sink());
        match passed.map_err(short)? == rest {
            true => Ok(bytes),
            false => Err("git cat-file: short output".into()),
        }
    }
}

impl Drop for Blobs {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::linked;

    #[test]
    fn links_lead_where_the_file_system_has_them_lead() {
        let to = |path, target| linked(path, target);
        assert_eq!(to("a/b/c.py", "d.py").as_deref(), Some("a/b/d.py"));
        assert_eq!(to("a/b/c.py", ".././d.py").as_deref(), Some("a/d.py"));
        assert_eq!(to("c.py", "x//d.py").as_deref(), Some("x/d.py"));
        assert_eq!(to("a/c.py", "../../d.py"), None);
        assert_eq!(to("a/c.py", "/etc/d.py"), None);
    }
}
