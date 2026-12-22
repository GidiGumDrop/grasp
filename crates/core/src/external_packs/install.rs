//! Putting a pack's files into the rules directory. Every file is compared three ways: as it was
//! installed, as it is now, and as the new pack has it. What somebody edited is never lost, and
//! either all of a change is made or none.

use super::lock::{self, Lock, Locked};
use super::pack::{Names, Pack, sha256};
use crate::rules::validate;
use crate::source::rule_files;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// A file's new content by its path, or None to remove it.
type Changes = Vec<(String, Option<Vec<u8>>)>;

#[derive(Default)]
pub struct Plan {
    pub changes: Changes,
    /// Edited here, and the same as before in the new pack: they stay as they are.
    pub kept: Vec<String>,
    /// Edited here, and different in the new pack too.
    pub clashes: Vec<String>,
}

/// What is at `path` in the rules directory. Links are not followed out of it.
fn there(dir: &Path, path: &str) -> Result<Option<Vec<u8>>, String> {
    let mut full = dir.to_path_buf();
    for part in path.split('/') {
        full.push(part);
        match std::fs::symlink_metadata(&full) {
            Ok(m) if m.is_symlink() => return Err(format!("{} is a link", full.display())),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", full.display())),
        }
    }
    let read = std::fs::read(&full);
    read.map(Some)
        .map_err(|e| format!("{}: {e}", full.display()))
}

/// The files of `old` that are not as they were installed.
pub fn edited(dir: &Path, old: &Locked) -> Result<Vec<String>, String> {
    let mut out = vec![];
    for (path, was) in &old.files {
        if there(dir, path)?.is_none_or(|now| sha256(&now) != *was) {
            out.push(path.clone());
        }
    }
    Ok(out)
}

impl Plan {
    /// What it takes to have `pack` where `old` is, or nothing yet. With `force` edits give way.
    pub fn new(dir: &Path, old: Option<&Locked>, pack: &Pack, force: bool) -> Result<Plan, String> {
        let none = BTreeMap::new();
        let (old, new) = (old.map_or(&none, |o| &o.files), pack.installed());
        let paths: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
        let mut plan = Plan::default();
        for path in paths {
            let was = old.get(path).cloned();
            let now = there(dir, path)?.map(|bytes| sha256(&bytes));
            let next = new.get(path).map(|bytes| sha256(bytes));
            if now == next {
                continue;
            }
            if force || now == was {
                let bytes = new.get(path).map(|bytes| bytes.to_vec());
                plan.changes.push((path.clone(), bytes));
            } else if next == was {
                plan.kept.push(path.clone());
            } else {
                plan.clashes.push(path.clone());
            }
        }
        Ok(plan)
    }

    /// Whether the rules are valid together once this is done, and none has another's name.
    pub fn check(&self, dir: &Path, pack: &Pack) -> Result<(), String> {
        let mut all: BTreeMap<String, String> = rule_files(dir)?.into_iter().collect();
        for (path, bytes) in self.changes.iter().filter(|(p, _)| p.ends_with(".lp")) {
            match bytes {
                _ if path.starts_with("fixtures/") => {}
                Some(b) => {
                    all.insert(path.clone(), String::from_utf8_lossy(b).into_owned());
                }
                None => {
                    all.remove(path);
                }
            }
        }
        let own = format!("packs/{}/", pack.manifest.name);
        for (path, text) in all.iter().filter(|(p, _)| !p.starts_with(&own)) {
            let rules = grasp_engine::read::parse(text).map_err(|e| format!("{path}: {e}"))?;
            let theirs = Names::of(&rules);
            if let Some(id) = theirs.ids.intersection(&pack.names.ids).next() {
                return Err(format!("{path} has a rule called `{id}` already"));
            }
            let mut helpers = theirs.helpers.iter();
            let taken = |(name, n): &&(String, usize)| {
                pack.names.helpers.contains(&(name.clone(), *n)) || pack.external.contains_key(name)
            };
            if let Some((name, n)) = helpers.find(taken) {
                return Err(format!("{path} defines `{name}/{n}` already"));
            }
        }
        let mut all: Vec<(String, String)> = all.into_iter().collect();
        all.sort_by(|(a, _), (b, _)| a.split('/').cmp(b.split('/')));
        validate(all)
            .map(|_| ())
            .map_err(|e| format!("the rules would not be valid with it:\n{e}"))
    }

    /// Make the changes, the lock file's with them, or undo those that were made.
    pub fn apply(mut self, dir: &Path, lock: &Lock) -> Result<(), String> {
        let text = lock::write(lock).into_bytes();
        self.changes.push((lock::FILE.into(), Some(text)));
        let mut undo: Changes = vec![];
        for (path, bytes) in &self.changes {
            let old = there(dir, path);
            let done = old.and_then(|old| {
                undo.push((path.clone(), old));
                put(dir, path, bytes.as_deref())
            });
            if let Err(e) = done {
                for (path, old) in undo.iter().rev() {
                    let _ = put(dir, path, old.as_deref());
                }
                return Err(format!("{e}. Nothing was changed"));
            }
        }
        Ok(())
    }
}

/// Write the file at `path`, or remove it and the directories that leaves empty.
fn put(dir: &Path, path: &str, bytes: Option<&[u8]>) -> Result<(), String> {
    let full = dir.join(path);
    let failed = |e: std::io::Error| format!("cannot write {}: {e}", full.display());
    if let Some(bytes) = bytes {
        let parent = full.parent().unwrap_or(dir);
        std::fs::create_dir_all(parent).map_err(failed)?;
        return std::fs::write(&full, bytes).map_err(failed);
    }
    match std::fs::remove_file(&full) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(failed(e)),
        _ => {}
    }
    let above = full.ancestors().skip(1).take_while(|d| *d != dir);
    for parent in above {
        if std::fs::remove_dir(parent).is_err() {
            break;
        }
    }
    Ok(())
}
