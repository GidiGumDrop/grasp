//! `packs.lock.json` in the rules directory: which packs are installed, exactly where each came
//! from, and the checksum of every file as it was then, which tells edits apart from updates.

use super::catalog::is_sha256;
use super::fetch::Source;
use super::manifest::{Version, check_name, formatted, line, only};
use super::pack::check_path;
use crate::json_parse::Value;
use std::collections::BTreeMap;
use std::path::Path;

pub const FILE: &str = "packs.lock.json";
const KEYS: [&str; 10] = [
    "name", "version", "path", "git", "dir", "rev", "commit", "catalog", "sha256", "files",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Locked {
    pub name: String,
    pub version: Version,
    pub source: Source,
    pub commit: Option<String>,
    /// Found in a catalog, which also says where newer ones are.
    pub catalog: bool,
    pub sha256: String,
    /// Checksums by path in the rules directory.
    pub files: BTreeMap<String, String>,
}

/// All of them, by name.
pub type Lock = BTreeMap<String, Locked>;

/// Whether a pack called `name` can have a file there. The lock says which files an update
/// removes, so it is not to be trusted with others.
fn is_its_file(name: &str, path: &str) -> bool {
    let own = [format!("packs/{name}/"), format!("fixtures/{name}-")];
    check_path(path).is_ok() && own.iter().any(|dir| path.starts_with(dir))
}

fn locked(value: &Value) -> Result<Locked, String> {
    only(value, &KEYS)?;
    let name = line(value, "name")?;
    check_name(&name)?;
    let maybe = |key: &str| value.get(key).map(|_| line(value, key)).transpose();
    let source = match maybe("path")? {
        Some(path) => Source::Local(path),
        None => {
            let dir = maybe("dir")?.unwrap_or_default();
            Source::git(&line(value, "git")?, &dir, maybe("rev")?)?
        }
    };
    let files = value.get("files").and_then(Value::as_obj).unwrap_or(&[]);
    let file = |(path, sum): &(String, Value)| {
        let sum = sum.as_str().filter(|s| is_sha256(s));
        let sum = sum.filter(|_| is_its_file(&name, path));
        let wrong = || format!("{name}: `{}` is no file of a pack", path.escape_debug());
        Ok((path.clone(), sum.ok_or_else(wrong)?.to_string()))
    };
    Ok(Locked {
        version: Version::parse(&line(value, "version")?)?,
        source,
        commit: maybe("commit")?,
        catalog: value.get("catalog").and_then(Value::as_bool) == Some(true),
        sha256: line(value, "sha256")?,
        files: files.iter().map(file).collect::<Result<_, String>>()?,
        name,
    })
}

fn parse(text: &str) -> Result<Lock, String> {
    let value = formatted(text)?;
    only(&value, &["format", "packs"])?;
    let packs = value.get("packs").and_then(Value::as_arr);
    let packs = packs.ok_or("`packs` is missing, or is not a list")?;
    let all = packs.iter().map(|p| {
        let one = locked(p)?;
        Ok((one.name.clone(), one))
    });
    all.collect()
}

pub fn read(rules_dir: &Path) -> Result<Lock, String> {
    let path = rules_dir.join(FILE);
    let wrong = |e: String| format!("{}: {e}", path.display());
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&text).map_err(wrong),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Lock::new()),
        Err(e) => Err(wrong(e.to_string())),
    }
}

/// The lock file's text.
pub fn write(lock: &Lock) -> String {
    let text = |s: &str| Value::Str(s.into());
    let pack = |p: &Locked| {
        let mut out = vec![("name", text(&p.name))];
        out.push(("version", text(&p.version.to_string())));
        match &p.source {
            Source::Local(path) => out.push(("path", text(path))),
            Source::Git { url, dir, rev } => {
                out.push(("git", text(url)));
                if !dir.is_empty() {
                    out.push(("dir", text(dir)));
                }
                out.extend(rev.as_ref().map(|rev| ("rev", text(rev))));
            }
        }
        out.extend(p.commit.as_ref().map(|c| ("commit", text(c))));
        if p.catalog {
            out.push(("catalog", Value::Bool(true)));
        }
        out.push(("sha256", text(&p.sha256)));
        let files = p.files.iter().map(|(path, sum)| (path.clone(), text(sum)));
        out.push(("files", Value::Obj(files.collect())));
        Value::Obj(out.into_iter().map(|(k, v)| (k.into(), v)).collect())
    };
    let all = Value::Obj(vec![
        ("format".into(), Value::Num("1".into())),
        (
            "packs".into(),
            Value::Arr(lock.values().map(pack).collect()),
        ),
    ]);
    all.pretty() + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lock(path: &str) -> Lock {
        let source = Source::git("https://example.com/a", "packs/p", Some("v1".into()));
        let one = Locked {
            name: "p".into(),
            version: Version::parse("1.0.0").expect("a version"),
            source: source.expect("an address"),
            commit: Some("c".repeat(40)),
            catalog: true,
            sha256: "0".repeat(64),
            files: [(path.to_string(), "a".repeat(64))].into(),
        };
        let mut local = one.clone();
        local.name = "q".into();
        local.source = Source::Local("../q".into());
        local.files.clear();
        [("p".into(), one), ("q".into(), local)].into()
    }

    #[test]
    fn what_is_locked_reads_the_same() {
        let lock = lock("packs/p/a.lp");
        assert_eq!(parse(&write(&lock)).as_ref(), Ok(&lock));
    }

    #[test]
    fn a_lock_cannot_name_files_of_others() {
        for path in [
            "../a",
            "packs/p/../../a",
            "packs/q/a.lp",
            "a.lp",
            "fixtures/x/a",
        ] {
            let e = parse(&write(&lock(path))).expect_err(path);
            assert!(e.contains("is no file of a pack"), "{path}: {e}");
        }
    }
}
