//! `grasp pack`: rules from elsewhere. A pack is a directory of `.lp` files and examples, in a Git
//! repository or on this machine. It is data: nothing in it is run. What is installed is pinned to
//! a commit and to checksums, and an update never overwrites what was edited here.

pub mod catalog;
pub mod fetch;
mod install;
pub mod lock;
pub mod manifest;
pub mod pack;

use crate::cli::{Failure, rules_dir};
use crate::once::Cache;
use crate::options::Args;
use crate::style::{Style, count};
use crate::text::short;
use catalog::Entry;
use fetch::{Scratch, Source};
use install::Plan;
use lock::{Lock, Locked};
use manifest::Version;
use pack::{Pack, sha256};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Where packs go, and what is needed to get them.
struct Place {
    /// The rules directory, and the project it is in.
    dir: PathBuf,
    project: PathBuf,
    /// For what is there only while a command runs.
    cache: PathBuf,
    lock: Lock,
}

/// A pack that was read and holds what it promises.
struct Ready {
    pack: Pack,
    source: Source,
    commit: Option<String>,
    catalog: bool,
}

pub fn run(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let (what, names) = match a.names.split_first() {
        Some((what, names)) => (what.as_str(), names),
        None => ("list", &[][..]),
    };
    let git_only = a.rev.is_some() || a.dir.is_some();
    if git_only && !matches!(what, "add" | "update") {
        let e = "--rev and --dir are for grasp pack add and update";
        return Err(Failure::Usage(e.into()));
    }
    match (what, names) {
        ("search", words) => search(a, words, out),
        ("list", []) => list(a, out),
        ("add", [from]) => add(a, from, out),
        ("add", _) => Err(Failure::Usage(
            "grasp pack add takes one pack: a name from grasp pack search, a directory or a Git address"
                .into(),
        )),
        ("update", names) => update(a, names, out),
        ("list", [more, ..]) => Err(Failure::Usage(format!("what is `{more}`?"))),
        _ => Err(Failure::Usage(format!(
            "grasp pack takes search, add, list or update, not `{what}`"
        ))),
    }
}

fn place(a: &Args) -> Result<Place, Failure> {
    let dir = rules_dir(a)?;
    let wrong = |e: String| Failure::Other(format!("{}: {e}", dir.display()));
    let full = std::fs::canonicalize(&dir).map_err(|e| wrong(e.to_string()))?;
    let cache = Cache::find(&full, &full);
    let cache = cache.ok_or_else(|| wrong("set GRASP_CACHE_DIR to a directory to use".into()))?;
    Ok(Place {
        lock: lock::read(&full).map_err(Failure::Other)?,
        project: full.parent().unwrap_or(&full).to_path_buf(),
        dir: full,
        cache: cache.dir,
    })
}

fn search(a: &Args, words: &[String], out: &mut dyn Write) -> Result<i32, Failure> {
    let s = Style::of(a);
    let all = catalog::load(a.catalog.as_deref()).map_err(Failure::Other)?;
    let found: Vec<&Entry> = all.iter().filter(|e| e.has(words)).collect();
    for e in &found {
        let name = s.place(&format!("{:<14}", e.name));
        let more = format!("{}, {}", e.version, e.languages.join(", "));
        writeln!(out, "{name}{}  {}", e.summary, s.dim(&format!("({more})")))?;
    }
    if found.is_empty() {
        writeln!(out, "No pack for that among {}", count(all.len(), "pack"))?;
    } else {
        writeln!(out, "\nAdd one with grasp pack add NAME")?;
    }
    Ok(0)
}

fn list(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let (s, at) = (Style::of(a), place(a)?);
    if at.lock.is_empty() {
        writeln!(out, "No packs from elsewhere: see grasp pack search")?;
    }
    for p in at.lock.values() {
        let name = s.place(&format!("{:<14}", p.name));
        writeln!(out, "{name}{}  {}", p.version, origin(&p.source, &p.commit))?;
        for path in install::edited(&at.dir, p).map_err(Failure::Other)? {
            writeln!(out, "  {} {path}", s.caution("edited here"))?;
        }
    }
    Ok(0)
}

/// Where it is from, with the start of the commit.
fn origin(source: &Source, commit: &Option<String>) -> String {
    let at = commit.as_ref().map(|c| format!(" at {}", first(c)));
    format!("{source}{}", at.unwrap_or_default())
}

/// Enough of a commit or checksum to know it by.
fn first(hex: &str) -> &str {
    hex.get(..12).unwrap_or(hex)
}

/// `path`, typed here, as the lock file has it: from the project on, so that it is right for
/// everyone who has both in the same places.
fn from_project(path: &str, project: &Path) -> Result<String, String> {
    if Path::new(path).is_absolute() {
        return Ok(path.into());
    }
    let full = std::fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
    let shared = full.components().zip(project.components());
    let shared = shared.take_while(|(a, b)| a == b).count();
    let up = project.components().skip(shared).map(|_| "..".into());
    let down = full.components().skip(shared);
    let down = down.map(|c| c.as_os_str().to_string_lossy().into_owned());
    let all: Vec<String> = up.chain(down).collect();
    Ok(if all.is_empty() {
        ".".into()
    } else {
        all.join("/")
    })
}

impl Place {
    /// Get the pack from `source`, and see that it is what `listed` promises and that it holds.
    fn ready(&self, a: &Args, source: Source, listed: Option<&Entry>) -> Result<Ready, Failure> {
        let wrong = |e: String| Failure::Other(format!("{source}: {e}"));
        let got = source.fetch(&self.project, &self.cache);
        let got = got.map_err(Failure::Other)?;
        let grasp = Version::of_grasp().map_err(Failure::Other)?;
        let pack = Pack::read(got.files, grasp).map_err(wrong)?;
        let sum = pack.sha256();
        let asked = [a.sha256.as_ref(), listed.map(|e| &e.sha256)];
        if let Some(want) = asked.into_iter().flatten().find(|want| **want != sum) {
            return Err(wrong(format!(
                "it is not the pack it should be: its checksum is {sum}, not {want}"
            )));
        }
        let (m, same) = (&pack.manifest, |e: &&Entry| {
            e.name == pack.manifest.name && e.version == pack.manifest.version
        });
        if let Some(e) = listed.filter(|e| !same(e)) {
            let (name, version) = (&m.name, m.version);
            return Err(wrong(format!(
                "it is {name} {version}, and the catalog says {} {}",
                e.name, e.version
            )));
        }
        let scratch = Scratch::new(&self.cache, "pack-test").map_err(Failure::Other)?;
        pack.test(&scratch).map_err(wrong)?;
        Ok(Ready {
            commit: got.commit,
            catalog: listed.is_some(),
            source,
            pack,
        })
    }

    /// Install it. What edits are in the way of is not done at all. Gives the number of files
    /// that changed, and those that were edited and stay.
    fn install(&mut self, ready: &Ready, force: bool) -> Result<(usize, Vec<String>), Failure> {
        let pack = &ready.pack;
        let name = &pack.manifest.name;
        let plan = Plan::new(&self.dir, self.lock.get(name), pack, force);
        let plan = plan.map_err(Failure::Other)?;
        if !plan.clashes.is_empty() {
            return Err(Failure::Other(format!(
                "{name} was not changed. These files were edited here, and it has others:\n  {}\n\
                 Move your changes to a rule file of your own, or give them up with --force.",
                plan.clashes.join("\n  ")
            )));
        }
        let fits = plan.check(&self.dir, pack);
        fits.map_err(|e| Failure::Other(format!("{name} was not changed: {e}")))?;
        let files = pack.installed().into_iter();
        let locked = Locked {
            name: name.clone(),
            version: pack.manifest.version,
            source: ready.source.clone(),
            commit: ready.commit.clone(),
            catalog: ready.catalog,
            sha256: pack.sha256(),
            files: files.map(|(path, b)| (path, sha256(b))).collect(),
        };
        let (changed, kept) = (plan.changes.len(), plan.kept.clone());
        let mut lock = self.lock.clone();
        lock.insert(name.clone(), locked);
        plan.apply(&self.dir, &lock).map_err(Failure::Other)?;
        self.lock = lock;
        Ok((changed, kept))
    }

    /// What there is left to do after rules changed.
    fn next(&self, out: &mut dyn Write) -> Result<(), Failure> {
        writeln!(
            out,
            "Agents follow what rules say, so read them. Then run grasp check to see what they find."
        )?;
        if self.dir.join("rules.sha256").is_file() {
            writeln!(out, "Run grasp lock to record that the rules changed.")?;
        }
        Ok(())
    }
}

fn in_catalog<'e>(all: &'e [Entry], name: &str) -> Result<&'e Entry, Failure> {
    all.iter().find(|e| e.name == name).ok_or_else(|| {
        Failure::Other(format!(
            "there is no pack `{name}` in the catalog: see grasp pack search. A directory is written ./{name}"
        ))
    })
}

fn add(a: &Args, from: &str, out: &mut dyn Write) -> Result<i32, Failure> {
    let mut at = place(a)?;
    let dir = a.dir.as_deref().unwrap_or("");
    let is_git = fetch::is_address(from);
    if !is_git && (a.rev.is_some() || a.dir.is_some()) {
        let e = "--rev and --dir go with a Git address";
        return Err(Failure::Usage(e.into()));
    }
    let ready = if is_git {
        let source = Source::git(from, dir, a.rev.clone()).map_err(Failure::Usage)?;
        at.ready(a, source, None)?
    } else if from.contains('/') || from.starts_with('.') {
        let path = from_project(from, &at.project).map_err(Failure::Other)?;
        at.ready(a, Source::Local(path), None)?
    } else {
        let all = catalog::load(a.catalog.as_deref()).map_err(Failure::Other)?;
        let entry = in_catalog(&all, from)?;
        at.ready(a, entry.source.clone(), Some(entry))?
    };
    let (name, version) = (&ready.pack.manifest.name, ready.pack.manifest.version);
    if at.lock.contains_key(name) {
        return Err(Failure::Other(format!(
            "{name} is there already: see grasp pack update"
        )));
    }
    at.install(&ready, a.force)?;
    let rules = count(ready.pack.names.ids.len(), "rule");
    let into = short(&at.dir.join("packs").join(name));
    writeln!(
        out,
        "{} {name} {version}: {rules} in {into}\nfrom {}\nsha256 {}",
        Style::of(a).good("Added"),
        origin(&ready.source, &ready.commit),
        ready.pack.sha256()
    )?;
    at.next(out)?;
    Ok(0)
}

/// Where the newest of `old` is: another revision if one is asked for, else where the catalog
/// says, else where it came from.
fn newest(
    a: &Args,
    old: &Locked,
    catalog: &mut Option<Vec<Entry>>,
) -> Result<(Source, Option<usize>), Failure> {
    if let Source::Git { url, dir, rev } = &old.source
        && (a.rev.is_some() || a.dir.is_some())
    {
        let (dir, rev) = (
            a.dir.as_ref().unwrap_or(dir),
            a.rev.as_ref().or(rev.as_ref()),
        );
        let source = Source::git(url, dir, rev.cloned()).map_err(Failure::Usage)?;
        return Ok((source, None));
    }
    if a.rev.is_some() || a.dir.is_some() {
        let e = format!("{} is from a directory: it has no --rev or --dir", old.name);
        return Err(Failure::Usage(e));
    }
    if !old.catalog {
        return Ok((old.source.clone(), None));
    }
    if catalog.is_none() {
        *catalog = Some(catalog::load(a.catalog.as_deref()).map_err(Failure::Other)?);
    }
    let all = catalog.as_deref().unwrap_or_default();
    let entry = in_catalog(all, &old.name)?;
    let i = all.iter().position(|e| e.name == entry.name);
    Ok((entry.source.clone(), i))
}

fn update(a: &Args, names: &[String], out: &mut dyn Write) -> Result<i32, Failure> {
    let (s, mut at) = (Style::of(a), place(a)?);
    let one_only = a.rev.is_some() || a.dir.is_some() || a.sha256.is_some();
    if one_only && names.len() != 1 {
        let e = "--rev, --dir and --sha256 are for one pack: name it";
        return Err(Failure::Usage(e.into()));
    }
    if let Some(name) = names.iter().find(|n| !at.lock.contains_key(*n)) {
        let e = format!("there is no pack `{name}` here: see grasp pack list");
        return Err(Failure::Other(e));
    }
    let asked = |p: &&Locked| names.is_empty() || names.contains(&p.name);
    let olds: Vec<Locked> = at.lock.values().filter(asked).cloned().collect();
    let (mut catalog, mut any) = (None, false);
    for old in &olds {
        let (source, entry) = newest(a, old, &mut catalog)?;
        let entry = entry.and_then(|i| catalog.as_ref()?.get(i));
        let ready = at.ready(a, source, entry)?;
        let new = &ready.pack.manifest;
        if new.name != old.name {
            let e = format!("{} is now a pack called {}", old.name, new.name);
            return Err(Failure::Other(e));
        }
        let (changed, kept) = at.install(&ready, a.force)?;
        any |= changed > 0;
        if changed > 0 {
            writeln!(
                out,
                "{} {} {} to {}: {}\nfrom {}\nsha256 {}",
                s.good("Updated"),
                old.name,
                old.version,
                new.version,
                count(changed, "file"),
                origin(&ready.source, &ready.commit),
                ready.pack.sha256()
            )?;
        } else {
            writeln!(out, "{} {} is up to date", old.name, new.version)?;
        }
        for path in kept {
            writeln!(out, "  {} {path}", s.caution("kept your changes to"))?;
        }
    }
    if olds.is_empty() {
        writeln!(out, "No packs from elsewhere to update")?;
    }
    if any {
        at.next(out)?;
    }
    Ok(0)
}
