//! Where a pack comes from, a directory or a Git repository, and its files read from there.
//! Nothing that is read is run: a repository is fetched without being checked out, so none of its
//! hooks, filters or submodules take part.

use super::pack::Intake;
use crate::source::Files;
use crate::source::git;
use std::path::{Path, PathBuf};

/// Fetched over these only. Others, such as ext::, can start programs.
const GIT: [&str; 24] = [
    "--git-dir=.",
    "-c",
    "protocol.allow=never",
    "-c",
    "protocol.https.allow=always",
    "-c",
    "protocol.ssh.allow=always",
    "-c",
    "protocol.file.allow=always",
    "-c",
    "protocol.version=2",
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "gc.auto=0",
    "-c",
    "maintenance.auto=false",
    // Give up on a server that sends next to nothing for half a minute.
    "-c",
    "http.lowSpeedLimit=100",
    "-c",
    "http.lowSpeedTime=30",
    "-c",
    "advice.detachedHead=false",
    "--no-pager",
];

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// Relative to the project, unless it was given as an absolute path.
    Local(String),
    Git {
        url: String,
        /// The pack's directory in the repository; empty for its root.
        dir: String,
        /// The branch, tag or commit asked for; the default branch if none was.
        rev: Option<String>,
    },
}

pub struct Fetched {
    pub files: Files,
    /// The commit they are from.
    pub commit: Option<String>,
}

/// A directory for the time of one command.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(cache: &Path, what: &str) -> Result<Scratch, String> {
        let dir = cache.join(format!("{what}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let made = std::fs::create_dir_all(cache).and_then(|()| std::fs::create_dir(&dir));
        made.map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `user@host:path`, as ssh takes it.
fn is_scp(text: &str) -> bool {
    let plain = |s: &str| {
        let ok = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_');
        !s.is_empty() && !s.starts_with('-') && s.bytes().all(ok)
    };
    let parts = text.split_once('@').and_then(|(user, rest)| {
        let (host, path) = rest.split_once(':')?;
        Some((user, host, path))
    });
    parts.is_some_and(|(user, host, path)| {
        plain(user) && plain(host) && !path.is_empty() && !path.starts_with([':', '-'])
    })
}

/// Whether `text` is meant as the address of a repository, a good one or not.
pub fn is_address(text: &str) -> bool {
    text.contains("::") || text.contains("://") || is_scp(text)
}

fn check_url(url: &str) -> Result<(), String> {
    if url
        .chars()
        .any(|c| c.is_whitespace() || super::manifest::is_hidden(c))
    {
        return Err(format!("`{}` is no address", url.escape_debug()));
    }
    let host = |rest: &str| rest.split('/').next().unwrap_or("").to_string();
    let secret = "leave user names and passwords out of the address: git asks its credential \
                  helper, and the address is written to the lock file";
    if let Some(rest) = url.strip_prefix("https://") {
        let host = host(rest);
        return match host.contains('@') {
            true => Err(secret.into()),
            false if host.is_empty() || host.starts_with('-') => {
                Err(format!("`{url}` names no server"))
            }
            false => Ok(()),
        };
    }
    if let Some(rest) = url.strip_prefix("ssh://") {
        let all = host(rest);
        let (user, host) = all.rsplit_once('@').unwrap_or(("git", &all));
        if user.contains(':') {
            return Err(secret.into());
        }
        if host.is_empty() || host.starts_with('-') || user.starts_with('-') {
            return Err(format!("`{url}` names no server"));
        }
        return Ok(());
    }
    if url.starts_with("file:///") || !url.contains("::") && is_scp(url) {
        return Ok(());
    }
    Err(format!(
        "`{url}`: packs come from https://, ssh:// and file:// addresses, and from directories"
    ))
}

/// A branch, a tag or a commit, and nothing else that git would take in its place.
fn check_rev(rev: &str) -> Result<(), String> {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'/' | b'+');
    let starts = rev.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
    if !starts || !rev.bytes().all(plain) || rev.contains("..") {
        return Err(format!(
            "`{}` is no branch, tag or commit",
            rev.escape_debug()
        ));
    }
    Ok(())
}

impl Source {
    pub fn git(url: &str, dir: &str, rev: Option<String>) -> Result<Source, String> {
        check_url(url)?;
        let dir = dir.trim_matches('/');
        if !dir.is_empty() {
            super::pack::check_path(dir)?;
        }
        rev.as_deref().map_or(Ok(()), check_rev)?;
        Ok(Source::Git {
            url: url.into(),
            dir: dir.into(),
            rev,
        })
    }

    /// The pack's files. `project` is what a relative path starts from.
    pub fn fetch(&self, project: &Path, cache: &Path) -> Result<Fetched, String> {
        match self {
            Source::Local(path) => Ok(Fetched {
                files: from_directory(&project.join(path))?,
                commit: None,
            }),
            Source::Git { url, dir, rev } => {
                from_git(url, dir, rev.as_deref().unwrap_or("HEAD"), cache)
            }
        }
    }
}

impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Source::Local(path) => f.write_str(path),
            Source::Git { url, dir, .. } if dir.is_empty() => f.write_str(url),
            Source::Git { url, dir, .. } => write!(f, "{dir} in {url}"),
        }
    }
}

fn from_directory(root: &Path) -> Result<Files, String> {
    let wrong = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let mut intake = Intake::default();
    let mut todo = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = todo.pop() {
        for e in std::fs::read_dir(&dir).map_err(|e| wrong(&dir, e))? {
            let e = e.map_err(|e| wrong(&dir, e))?;
            let name = e.file_name();
            let name = name.to_string_lossy();
            let (path, full) = (format!("{prefix}{name}"), e.path());
            // Not followed: a link is told apart from what it leads to.
            let m = e.metadata().map_err(|e| wrong(&full, e))?;
            if m.is_dir() && Intake::enters(&path) {
                todo.push((full, format!("{path}/")));
            } else if !m.is_dir() && Intake::wants(&path) {
                intake.admit(&path, m.is_file(), m.len())?;
                let bytes = std::fs::read(&full).map_err(|e| wrong(&full, e))?;
                intake.files.insert(path, bytes);
            }
        }
    }
    Ok(intake.files)
}

/// Git, in the bare repository `at`.
fn run(at: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    git(at, &[&GIT[..], args].concat())
}

fn text(out: Vec<u8>) -> String {
    String::from_utf8_lossy(&out).trim().to_string()
}

fn from_git(url: &str, dir: &str, rev: &str, cache: &Path) -> Result<Fetched, String> {
    let scratch = Scratch::new(cache, "pack-git")?;
    let at = scratch.0.as_path();
    run(at, &["init", "-q", "--bare", "--template="])?;
    let fetch = ["fetch", "-q", "--depth=1", "--no-tags"];
    let from = ["--no-recurse-submodules", "--", url, rev];
    run(at, &[&fetch[..], &from].concat()).map_err(|e| {
        // What git says, without all that it was asked.
        let said = e.split_once(&format!("{url} {rev}: "));
        let said = said.map_or(e.as_str(), |(_, said)| said);
        format!("cannot fetch {rev} from {url}: {said}")
    })?;
    let commit = run(at, &["rev-parse", "--verify", "FETCH_HEAD^{commit}"])?;
    let commit = text(commit);
    let tree = format!("{commit}:{dir}");
    let listing = run(at, &["ls-tree", "-r", "-z", "-l", &tree])
        .map_err(|_| format!("there is no {dir} in {url} at {rev}"))?;
    let mut intake = Intake::default();
    for entry in listing.split(|&b| b == 0).filter(|e| !e.is_empty()) {
        let entry = String::from_utf8_lossy(entry);
        let Some((meta, path)) = entry.split_once('\t') else {
            continue;
        };
        if !Intake::wants(path) {
            continue;
        }
        let meta: Vec<&str> = meta.split_whitespace().collect();
        let [mode, _, blob, size] = meta[..] else {
            return Err(format!("git ls-tree: cannot read `{entry}`"));
        };
        // Links are 120000, and repositories inside repositories 160000.
        let size = size.parse().unwrap_or(0);
        intake.admit(path, mode.starts_with("100"), size)?;
        let bytes = run(at, &["cat-file", "blob", blob])?;
        intake.files.insert(path.into(), bytes);
    }
    Ok(Fetched {
        files: intake.files,
        commit: Some(commit),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_addresses_are_fetched() {
        for url in [
            "https://example.com/a/b",
            "ssh://git@example.com/a.git",
            "file:///srv/packs.git",
            "git@example.com:a/b.git",
        ] {
            assert!(is_address(url) && check_url(url).is_ok(), "{url}");
        }
        for url in [
            "ext::sh -c id",
            "ext::sh",
            "http://example.com/a",
            "git://example.com/a",
            "https://user:pass@example.com/a",
            "https://token@example.com/a",
            "ssh://git:pass@example.com/a",
            "ssh://-oProxyCommand=id/a",
            "ssh://git@-oProxyCommand=id/a",
            "https:///a",
            "https://example.com/a\nb",
            "a@b::c",
        ] {
            assert!(is_address(url) && check_url(url).is_err(), "{url}");
        }
        assert!(!is_address("../packs/a") && !is_address("django"));
        assert!(!is_scp("-o@host:a") && !is_scp("git@-host:a"));
    }

    #[test]
    fn a_revision_cannot_be_an_option_or_a_refspec() {
        for rev in ["main", "v1.0.0", "feature/x", "0a1b2c"] {
            assert!(check_rev(rev).is_ok(), "{rev}");
        }
        for rev in ["", "--upload-pack=id", "+main", "a:b", "a..b", "a b", "a^"] {
            assert!(check_rev(rev).is_err(), "{rev}");
        }
    }
}
