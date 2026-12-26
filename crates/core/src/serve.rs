//! `grasp serve`: a long-running process per repository that keeps each session (trees, IRs,
//! links, facts, derived conclusions) in memory, so a check costs what changed since the last
//! one. That takes far more memory than the state a check leaves on disk, so one runs only
//! where someone starts it.
//!
//! `grasp check` and `grasp spec` ask a running server over a Unix socket, and answer
//! themselves when there is none. A server answers only clients built from the same binary and
//! stops when the binary changes, after an idle hour, or when its socket is taken away.

use crate::check::Session;
use crate::cli::{self, Failure};
use crate::help::help;
use crate::options::Args;
use crate::style::Style;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

const IDLE: Duration = Duration::from_secs(3600);
const MAX_SESSIONS: usize = 2;
const DEFAULT_MAX_MEMORY_MB: usize = 3500;

fn max_memory_mb() -> usize {
    std::env::var("GRASP_MAX_MEMORY_MB")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(DEFAULT_MAX_MEMORY_MB)
}

/// What a reply carries: exit code, standard output, standard error.
pub type Reply = (i32, Vec<u8>, Vec<u8>);

/// Which build this is: a server and its clients must agree.
fn build() -> String {
    let exe = std::env::current_exe().ok();
    let m = exe.as_ref().and_then(|e| std::fs::metadata(e).ok());
    let t = m
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok());
    format!(
        "{}:{}:{}",
        env!("CARGO_PKG_VERSION"),
        m.map_or(0, |m| m.len()),
        t.map_or(0, |t| t.as_nanos())
    )
}

fn socket(root: &Path, rules: &Path) -> PathBuf {
    let mut h = DefaultHasher::new();
    (root, rules).hash(&mut h);
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(std::env::temp_dir)
        .join("grasp");
    dir.join(format!("{:016x}.sock", h.finish()))
}

/// The command line with every path absolute, as the server will run it.
fn absolute(a: &Args) -> Result<(Args, PathBuf), Failure> {
    let mut a = a.clone();
    a.root = std::fs::canonicalize(&a.root)?;
    let rules = std::fs::canonicalize(cli::rules_dir(&a)?)?;
    a.rules = Some(rules.clone());
    if let Some(b) = &a.baseline {
        a.baseline = Some(std::path::absolute(b)?);
    }
    Ok((a, rules))
}

fn encode(a: &Args) -> Vec<u8> {
    let opt = |x: &Option<String>| x.clone().unwrap_or_default();
    let path = |x: &Option<PathBuf>| {
        x.as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    };
    let flag = |b: bool| if b { "1" } else { "" }.to_string();
    let fields = [
        build(),
        a.cmd.clone(),
        a.root.display().to_string(),
        path(&a.rules),
        opt(&a.base),
        path(&a.baseline),
        flag(a.json),
        flag(a.verbose),
        flag(a.errors_only),
        opt(&a.path),
        flag(a.no_examples),
        flag(a.compact),
        a.budget.map(|n| n.to_string()).unwrap_or_default(),
        flag(a.color == Some(true)),
    ];
    fields.join("\0").into_bytes()
}

fn decode(raw: &[u8]) -> Option<(String, Args)> {
    let text = String::from_utf8(raw.to_vec()).ok()?;
    let f: Vec<&str> = text.split('\0').collect();
    let [
        build,
        cmd,
        root,
        rules,
        base,
        baseline,
        json,
        verbose,
        errors_only,
        path,
        no_examples,
        compact,
        budget,
        color,
    ] = f[..]
    else {
        return None;
    };
    let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
    let a = Args {
        cmd: cmd.into(),
        root: root.into(),
        rules: some(rules).map(PathBuf::from),
        base: some(base),
        baseline: some(baseline).map(PathBuf::from),
        json: !json.is_empty(),
        verbose: !verbose.is_empty(),
        errors_only: !errors_only.is_empty(),
        path: some(path),
        no_examples: !no_examples.is_empty(),
        compact: !compact.is_empty(),
        budget: if budget.is_empty() {
            None
        } else {
            Some(budget.parse().ok()?)
        },
        color: Some(!color.is_empty()),
        no_server: true,
        ..Default::default()
    };
    Some((build.into(), a))
}

fn request(sock: &Path, a: &Args) -> Option<Reply> {
    let mut s = UnixStream::connect(sock).ok()?;
    s.write_all(&encode(a)).ok()?;
    s.shutdown(std::net::Shutdown::Write).ok()?;
    let mut raw = vec![];
    s.read_to_end(&mut raw).ok()?;
    let nl = raw.iter().position(|&b| b == b'\n')?;
    let head = String::from_utf8_lossy(&raw[..nl]).into_owned();
    let (code, len) = head.split_once(' ')?;
    let (code, len): (i32, usize) = (code.parse().ok()?, len.parse().ok()?);
    let body = raw.get(nl + 1..)?;
    Some((code, body.get(..len)?.to_vec(), body.get(len..)?.to_vec()))
}

/// Whether a running server can answer this: it knows only the plain options.
pub fn can_answer(a: &Args) -> bool {
    matches!(a.cmd.as_str(), "check" | "spec")
        && !a.no_server
        && !a.no_cache
        && !matches!(a.format.as_deref(), Some("sarif" | "gcc"))
        && a.facts.is_empty()
        && a.scip.is_empty()
        && !a.verify_rules
        && a.rules_hash.is_none()
        && a.profile.is_none()
        && a.baseline_mode.is_none()
        && a.max_memory_mb.is_none()
        && std::env::var_os("GRASP_NO_SERVER").is_none()
}

/// The answer of a running server, or None when there is none of this build: then the caller
/// answers itself.
pub fn ask(a: &Args) -> Option<Reply> {
    let (a, rules) = absolute(a).ok()?;
    // Paths are sent as text.
    let paths = [Some(&a.root), a.rules.as_ref(), a.baseline.as_ref()];
    if paths.into_iter().flatten().any(|p| p.to_str().is_none()) {
        return None;
    }
    // A server from another build answers -1 and stops.
    request(&socket(&a.root, &rules), &a).filter(|(code, ..)| *code >= 0)
}

/// When each rule file last changed: rules are reloaded when this does.
fn rules_stamp(dir: &Path) -> Vec<(PathBuf, Option<SystemTime>, u64)> {
    fn walk(d: &Path, out: &mut Vec<(PathBuf, Option<SystemTime>, u64)>) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            if e.file_name() == "fixtures" {
                continue;
            }
            let Ok(ft) = e.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let p = e.path();
            if ft.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "lp") {
                let m = e.metadata().ok();
                out.push((
                    p,
                    m.as_ref().and_then(|m| m.modified().ok()),
                    m.map_or(0, |m| m.len()),
                ));
            }
        }
    }
    let mut out = vec![];
    walk(dir, &mut out);
    out.sort();
    out
}

fn commit(root: &Path, rev: &str) -> Result<String, String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--verify", &format!("{rev}^{{commit}}")])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("unknown revision {rev}"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

struct Server {
    root: PathBuf,
    rules: PathBuf,
    stamp: Vec<(PathBuf, Option<SystemTime>, u64)>,
    /// Base commit ("" for none) -> its session, most recently used last.
    sessions: Vec<(String, Session)>,
}

impl Server {
    fn answer(&mut self, a: &Args) -> Reply {
        let (mut out, mut err) = (vec![], vec![]);
        let code = match self.run(a, &mut out) {
            Ok(code) => code,
            Err(f) => report(f, Style::of(a), &mut err),
        };
        (code, out, err)
    }

    fn run(&mut self, a: &Args, out: &mut Vec<u8>) -> Result<i32, Failure> {
        let stamp = rules_stamp(&self.rules);
        if stamp != self.stamp {
            self.sessions.clear();
            self.stamp = stamp;
        }
        let base = match &a.base {
            Some(rev) => commit(&self.root, rev).map_err(Failure::Other)?,
            None => String::new(),
        };
        if crate::guard::rss_mb().is_some_and(|m| m > max_memory_mb()) && self.sessions.len() > 1 {
            self.sessions.remove(0);
        }
        let i = match self.sessions.iter().position(|(b, _)| *b == base) {
            Some(i) => i,
            None => {
                let rules = cli::load(&self.rules)?;
                let s = Session::new(
                    rules,
                    &self.root,
                    (!base.is_empty()).then_some(base.as_str()),
                )
                .map_err(Failure::Other)?;
                if self.sessions.len() >= MAX_SESSIONS {
                    self.sessions.remove(0);
                }
                self.sessions.push((base.clone(), s));
                self.sessions.len() - 1
            }
        };
        let entry = self.sessions.remove(i);
        self.sessions.push(entry);
        let s = &mut self.sessions.last_mut().expect("just pushed").1;
        let done = cli::run(a, out, Some(s));
        if matches!(done, Err(Failure::Other(_))) {
            self.sessions.pop(); // it may have stopped halfway
        }
        done
    }
}

/// How main reports a failure: the message, and the exit code.
pub fn report(f: Failure, style: Style, err: &mut dyn Write) -> i32 {
    let error = style.bad("error");
    let _ = match f {
        Failure::Help(command) => {
            let _ = writeln!(err, "{}", help(command.as_deref(), style));
            return 0;
        }
        Failure::Version => {
            let _ = writeln!(err, "grasp {}", env!("CARGO_PKG_VERSION"));
            return 0;
        }
        Failure::Closed => Ok(()),
        Failure::Usage(m) => writeln!(err, "{error}: {m}\ngrasp --help shows how to use it."),
        Failure::Rules(m) => writeln!(err, "{error}: the rules are not valid\n{m}"),
        Failure::Other(m) => writeln!(err, "{error}: {m}"),
    };
    2
}

/// Answer clients until idle, replaced, or built anew.
pub fn serve(a: &Args) -> Result<i32, Failure> {
    let (a, rules) = absolute(a)?;
    let sock = socket(&a.root, &rules);
    std::fs::create_dir_all(sock.parent().expect("a socket has a directory"))?;
    if UnixStream::connect(&sock).is_ok() {
        return Ok(0); // one is running already
    }
    let _ = std::fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).map_err(|e| {
        let hint = "set XDG_RUNTIME_DIR to a directory with a short path if this one is too long";
        Failure::Other(format!("cannot listen at {}: {e}\n{hint}", sock.display()))
    })?;
    let me = build();
    let mut server = Server {
        root: a.root.clone(),
        rules: rules.clone(),
        stamp: rules_stamp(&rules),
        sessions: vec![],
    };
    let start = Instant::now();
    let last = Arc::new(AtomicU64::new(0));
    watchdog(sock.clone(), me.clone(), start, last.clone());
    for conn in listener.incoming() {
        let Ok(mut conn) = conn else { continue };
        last.store(start.elapsed().as_secs(), Ordering::Relaxed);
        if !answer(&mut conn, &mut server, &me) {
            break;
        }
        last.store(start.elapsed().as_secs(), Ordering::Relaxed);
    }
    let _ = std::fs::remove_file(&sock);
    Ok(0)
}

fn inode(p: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(p).map(|m| m.ino()).ok()
}

/// Ends the server when it has been idle too long, when another server took its socket's name
/// (then this one is unreachable), or when the binary was rebuilt.
fn watchdog(sock: PathBuf, me: String, start: Instant, last: Arc<AtomicU64>) {
    let mine = inode(&sock);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(2));
            let idle = start.elapsed().as_secs() - last.load(Ordering::Relaxed);
            let taken = inode(&sock) != mine;
            if idle > IDLE.as_secs()
                || taken
                || build() != me
                || crate::guard::rss_mb().is_some_and(|m| m > max_memory_mb())
            {
                if !taken {
                    let _ = std::fs::remove_file(&sock);
                }
                std::process::exit(0);
            }
        }
    });
}

/// Answers one request. False when the client was built differently: then this server is out
/// of date and stops.
fn answer(conn: &mut UnixStream, server: &mut Server, me: &str) -> bool {
    let _ = conn.set_read_timeout(Some(Duration::from_secs(30)));
    let mut raw = vec![];
    if conn.read_to_end(&mut raw).is_err() {
        return true;
    }
    let Some((build, req)) = decode(&raw) else {
        return true;
    };
    if build != me {
        let _ = conn.write_all(b"-1 0\n");
        return false;
    }
    let (code, out, err) = server.answer(&req);
    let _ = conn.write_all(format!("{code} {}\n", out.len()).as_bytes());
    let _ = conn.write_all(&out);
    let _ = conn.write_all(&err);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_warm_server_keeps_the_requested_guidance_budget() {
        for budget in [None, Some(0), Some(50)] {
            let request = Args {
                cmd: "spec".into(),
                path: Some("app/cart.py".into()),
                compact: true,
                budget,
                color: Some(false),
                ..Args::default()
            };
            let (_, decoded) = decode(&encode(&request)).unwrap();
            assert!(decoded.compact);
            assert_eq!(decoded.budget, budget);
            assert_eq!(decoded.path, request.path);
            assert_eq!(decoded.color, Some(false));
        }
    }
}
