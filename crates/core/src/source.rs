//! Snapshots of a source tree: `(path, bytes)` for each source file, from the working tree or
//! from a git revision, and cheap stamps to tell which files changed.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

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

/// Python's `fnmatch.fnmatchcase`: `*` matches anything, `/` included; `?` one character;
/// `[seq]` and `[!seq]` a set.
pub fn glob(pattern: &str, s: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), s.chars().collect());
    // Positions to resume from after the last `*`.
    let (mut i, mut j, mut star) = (0, 0, None::<(usize, usize)>);
    while j < t.len() {
        let step = match p.get(i) {
            Some('*') => {
                star = Some((i, j));
                i += 1;
                continue;
            }
            Some('?') => Some(1),
            Some('[') => set(&p[i..], t[j]),
            Some(&c) => (c == t[j]).then_some(1),
            None => None,
        };
        match (step, star) {
            (Some(n), _) => {
                i += n;
                j += 1;
            }
            (None, Some((si, sj))) => {
                i = si + 1;
                j = sj + 1;
                star = Some((si, sj + 1));
            }
            (None, None) => return false,
        }
    }
    p[i..].iter().all(|&c| c == '*')
}

/// Whether `[..]` at the start of `p` matches `c`: the pattern length it used, or None. A `[`
/// with no closing `]` is a literal `[`.
fn set(p: &[char], c: char) -> Option<usize> {
    let mut k = 1;
    let neg = matches!(p.get(k), Some('!'));
    k += usize::from(neg);
    let start = k;
    let mut hit = false;
    while k < p.len() && (p[k] != ']' || k == start) {
        if p.get(k + 1) == Some(&'-') && p.get(k + 2).is_some_and(|&e| e != ']') {
            hit |= p[k] <= c && c <= p[k + 2];
            k += 3;
        } else {
            hit |= p[k] == c;
            k += 1;
        }
    }
    if k >= p.len() {
        return (c == '[').then_some(1);
    }
    (hit != neg).then_some(k + 1)
}

/// The one test of what is source, so the working tree and a git revision always agree.
pub fn wanted(path: &str, exclude: &[String]) -> bool {
    let dirs: Vec<&str> = path.split('/').collect();
    let dirs = &dirs[..dirs.len() - 1];
    (path.ends_with(".py")
        || path.ends_with(".rs")
        || path.ends_with(".go")
        || grasp_typescript::is_source(path)
        || crate::program::is_manifest(path))
        && !dirs.iter().any(|d| SKIP.contains(d) || d.starts_with('.'))
        && !exclude.iter().any(|g| glob(g, path))
}

/// Every source file under `root`, as (relative path, full path), sorted as `os.walk` visits them.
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
            if wanted(&rel, exclude) {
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

pub fn read_all(root: &Path, exclude: &[String]) -> Vec<(String, Vec<u8>)> {
    let listed = walk(root, exclude);
    if listed.len() < 64 {
        return listed
            .into_iter()
            .map(|(p, full)| (p, std::fs::read(full).unwrap_or_default()))
            .collect();
    }
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(listed.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    type FileEntry = (String, Vec<u8>);
    let done: Vec<Vec<(usize, FileEntry)>> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut mine = vec![];
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some((p, full)) = listed.get(i) else {
                            return mine;
                        };
                        mine.push((i, (p.clone(), std::fs::read(full).unwrap_or_default())));
                    }
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap()).collect()
    });
    let mut out: Vec<Option<(String, Vec<u8>)>> = (0..listed.len()).map(|_| None).collect();
    for (i, item) in done.into_iter().flatten() {
        out[i] = Some(item);
    }
    out.into_iter().map(Option::unwrap).collect()
}

pub fn from_dir(root: &Path, exclude: &[String]) -> Files {
    walk(root, exclude)
        .into_iter()
        .map(|(p, full)| (p, std::fs::read(full).unwrap_or_default()))
        .collect()
}

/// Modification time, change time, size and inode: a file with the same stamp is taken to be
/// unchanged.
pub type Stamp = (i64, i64, u64, u64);

pub fn stamps(root: &Path, exclude: &[String]) -> BTreeMap<String, Stamp> {
    use std::os::unix::fs::MetadataExt;
    let mut out = BTreeMap::new();
    for (p, full) in walk(root, exclude) {
        if let Ok(m) = std::fs::metadata(&full) {
            let ns = |s: i64, n: i64| s * 1_000_000_000 + n;
            out.insert(
                p,
                (
                    ns(m.mtime(), m.mtime_nsec()),
                    ns(m.ctime(), m.ctime_nsec()),
                    m.size(),
                    m.ino(),
                ),
            );
        }
    }
    out
}

pub fn read(root: &Path, path: &str) -> Vec<u8> {
    std::fs::read(root.join(path)).unwrap_or_default()
}

fn git(root: &Path, args: &[&str], input: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if let Some(data) = input {
        let mut stdin = child.stdin.take().expect("stdin is piped");
        let data = data.to_vec();
        // Written from another thread: git's output could otherwise fill its pipe first.
        std::thread::spawn(move || stdin.write_all(&data));
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

/// The tree at `rev`, limited to `root` (which may be a subdirectory).
pub fn from_git(root: &Path, rev: &str, exclude: &[String]) -> Result<Files, String> {
    let listing = git(root, &["ls-tree", "-r", "-z", rev, "."], None)?;
    let mut entries = vec![];
    for e in listing.split(|&b| b == 0).filter(|e| !e.is_empty()) {
        let Some(tab) = e.iter().position(|&b| b == b'\t') else {
            continue;
        };
        let meta: Vec<&[u8]> = e[..tab].split(|&b| b == b' ').collect();
        let path = String::from_utf8_lossy(&e[tab + 1..]).into_owned();
        if meta.get(1) == Some(&&b"blob"[..]) && wanted(&path, exclude) {
            entries.push((path, meta[2].to_vec()));
        }
    }
    let mut out = Files::new();
    if entries.is_empty() {
        return Ok(out);
    }
    let mut ask: Vec<u8> = entries
        .iter()
        .flat_map(|(_, sha)| [&sha[..], b"\n"].concat())
        .collect();
    ask.push(b'\n');
    let raw = git(root, &["cat-file", "--batch"], Some(&ask))?;
    let mut i = 0;
    for (path, _) in entries {
        let tail = raw.get(i..).ok_or("git cat-file: short output")?;
        let end = i + tail
            .iter()
            .position(|&b| b == b'\n')
            .ok_or("git cat-file: short output")?;
        let header = String::from_utf8_lossy(&raw[i..end]);
        let size: usize = header
            .split(' ')
            .nth(2)
            .and_then(|s| s.parse().ok())
            .ok_or("git cat-file: bad header")?;
        let start = end.checked_add(1).ok_or("git cat-file: overflow")?;
        let stop = start.checked_add(size).ok_or("git cat-file: overflow")?;
        let slice = raw.get(start..stop).ok_or("git cat-file: short output")?;
        out.insert(path, slice.to_vec());
        i = stop.checked_add(1).ok_or("git cat-file: overflow")?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::glob;

    #[test]
    fn globs_match_as_fnmatchcase_does() {
        let cases = [
            ("migrations/*", "migrations/a/b.py", true),
            ("*.py", "a/b.py", true),
            ("src/*.py", "src/grasp/x.py", true),
            ("tests/*.py", "src/tests/x.py", false),
            ("a?c", "abc", true),
            ("a?c", "ac", false),
            ("[ab]x", "bx", true),
            ("[!ab]x", "bx", false),
            ("[a-c]x", "cx", true),
            ("[x", "[x", true),
            ("*", "", true),
            ("a*b*c", "aXbYbc", true),
            ("a*b*c", "aXbY", false),
        ];
        for (p, s, want) in cases {
            assert_eq!(glob(p, s), want, "{p} {s}");
        }
    }
}
