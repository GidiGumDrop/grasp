//! The list of packs that `grasp pack search` looks through: where each one is, and the checksum
//! it has to have.

use super::fetch::Source;
use super::manifest::{Version, check_name, formatted, languages, line, only};
use crate::json_parse::Value;
use std::path::Path;

/// The packs that grasp's own repository lists, as they were when this grasp was built.
const COMMUNITY: &str = include_str!("../../../../community/catalog.json");
const KEYS: [&str; 8] = [
    "name",
    "version",
    "summary",
    "languages",
    "git",
    "dir",
    "rev",
    "sha256",
];

pub struct Entry {
    pub name: String,
    pub version: Version,
    pub summary: String,
    pub languages: Vec<String>,
    pub source: Source,
    pub sha256: String,
}

/// A checksum, as it is written.
pub fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn entry(value: &Value, own: bool) -> Result<Entry, String> {
    only(value, &KEYS)?;
    let name = line(value, "name")?;
    let about = |e: String| format!("{name}: {e}");
    check_name(&name)?;
    let has = |key: &str| value.get(key).is_some();
    let rev = if has("rev") {
        let rev = line(value, "rev").map_err(about)?;
        let whole = rev.len() == 40 && rev.bytes().all(|b| b.is_ascii_hexdigit());
        whole.then_some(rev)
    } else {
        // A pack next to the catalog cannot name the commit that they are both part of. The
        // release this grasp was built from has it, and the checksum says whether that is it.
        own.then(|| format!("v{}", env!("CARGO_PKG_VERSION")))
    };
    let rev = rev.ok_or_else(|| about("`rev` has to be a whole commit".into()))?;
    let dir = if has("dir") {
        line(value, "dir").map_err(about)?
    } else {
        String::new()
    };
    let sha256 = line(value, "sha256").map_err(about)?;
    if !is_sha256(&sha256) {
        return Err(about("`sha256` is no checksum".into()));
    }
    let url = line(value, "git").map_err(about)?;
    Ok(Entry {
        version: Version::parse(&line(value, "version").map_err(about)?).map_err(about)?,
        summary: line(value, "summary").map_err(about)?,
        languages: languages(value).map_err(about)?,
        source: Source::git(&url, &dir, Some(rev)).map_err(about)?,
        sha256,
        name,
    })
}

fn read(text: &str, own: bool) -> Result<Vec<Entry>, String> {
    let value = formatted(text)?;
    only(&value, &["format", "packs"])?;
    let packs = value.get("packs").and_then(Value::as_arr);
    let packs = packs.ok_or("`packs` is missing, or is not a list")?;
    packs.iter().map(|p| entry(p, own)).collect()
}

/// The packs `file` lists, or grasp's own list.
pub fn load(file: Option<&Path>) -> Result<Vec<Entry>, String> {
    let Some(file) = file else {
        return read(COMMUNITY, true).map_err(|e| format!("the catalog: {e}"));
    };
    let wrong = |e: String| format!("{}: {e}", file.display());
    let text = std::fs::read_to_string(file).map_err(|e| wrong(e.to_string()))?;
    read(&text, false).map_err(wrong)
}

impl Entry {
    /// Whether every one of `words` is in its name, its summary or its languages.
    pub fn has(&self, words: &[String]) -> bool {
        let languages = self.languages.join(" ");
        let all = format!("{} {} {languages}", self.name, self.summary).to_lowercase();
        words.iter().all(|w| all.contains(&w.to_lowercase()))
    }
}
