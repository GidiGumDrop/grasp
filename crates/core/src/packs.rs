//! The rule packs that `grasp init` installs. A pack is a directory under `packs/`, laid out like
//! a rules directory: `.lp` files, and examples under `fixtures/`. All are compiled in.

use std::path::Path;

pub struct Pack {
    pub name: &'static str,
    /// What it keeps from happening, in a few words.
    pub summary: &'static str,
    /// The languages it is for; none when it is for all.
    pub langs: &'static [&'static str],
    /// Whether `grasp init` installs it unasked where its language is used.
    pub default: bool,
    /// A package that has to be in use for that, too.
    pub needs: Option<&'static str>,
}

const fn pack(name: &'static str, langs: &'static [&'static str], summary: &'static str) -> Pack {
    Pack {
        name,
        summary,
        langs,
        default: true,
        needs: None,
    }
}

pub static PACKS: &[Pack] = &[
    pack("tests", &[], "deleted, skipped, weakened and empty tests"),
    pack(
        "errors",
        &["python", "typescript", "go"],
        "errors that disappear",
    ),
    pack(
        "security",
        &[],
        "shell injection, eval, unsafe pickles, guessable tokens",
    ),
    pack(
        "async",
        &["python", "typescript", "rust"],
        "missing await, blocking calls in async code",
    ),
    pack(
        "cleanup",
        &[],
        "unused and duplicated functions, breakpoints, todo!()",
    ),
    pack("go", &["go"], "contexts stored in structs"),
    pack(
        "bash",
        &["bash"],
        "downloads run unread, unquoted rm -r, failures nobody hears of",
    ),
    Pack {
        needs: Some("fastapi"),
        ..pack(
            "fastapi",
            &["python"],
            "routes without authentication, or that lost it",
        )
    },
    Pack {
        default: false,
        ..pack("size", &[], "long files and functions")
    },
    Pack {
        default: false,
        ..pack(
            "cve",
            &[],
            "vulnerable packages that the code really imports (see osv)",
        )
    },
];

/// What every pack builds on.
const BASE: &str = "base";

static FILES: &[(&str, &str, &str)] = include!(concat!(env!("OUT_DIR"), "/packs.rs"));

impl Pack {
    /// The files it puts in a rules directory, by their path there.
    pub fn files(&self) -> impl Iterator<Item = (&'static str, &'static str)> {
        let own = self.name;
        FILES
            .iter()
            .filter(move |(pack, _, _)| *pack == own || *pack == BASE)
            .map(|&(_, path, text)| (path, text))
    }

    pub fn is_for(&self, langs: &[&str]) -> bool {
        self.langs.is_empty() || self.langs.iter().any(|l| langs.contains(l))
    }
}

/// The files every pack builds on.
pub fn base() -> impl Iterator<Item = (&'static str, &'static str)> {
    let of_base = FILES.iter().filter(|(pack, _, _)| *pack == BASE);
    of_base.map(|&(_, path, text)| (path, text))
}

pub fn find(name: &str) -> Option<&'static Pack> {
    PACKS.iter().find(|p| p.name == name)
}

/// Write `text` to `path` in the rules directory, unless there is such a file already.
pub fn put(rules_dir: &Path, path: &str, text: &str) -> Result<(), String> {
    let target = rules_dir.join(path);
    if target.exists() {
        return Ok(());
    }
    let failed = |e: std::io::Error| format!("cannot write {}: {e}", target.display());
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    std::fs::write(&target, text).map_err(failed)
}

/// Write the files of `pack`. Those that were there with another text are left as they are: their
/// paths are returned.
pub fn install(rules_dir: &Path, pack: &Pack) -> Result<Vec<&'static str>, String> {
    let mut kept = vec![];
    for (path, text) in pack.files() {
        put(rules_dir, path, text)?;
        if !std::fs::read(rules_dir.join(path)).is_ok_and(|t| t == text.as_bytes()) {
            kept.push(path);
        }
    }
    Ok(kept)
}
