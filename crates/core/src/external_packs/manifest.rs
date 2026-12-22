//! `grasp-pack.json`: what a pack says about itself, and which versions of grasp it is for.

use crate::json_parse::{Value, parse};

/// The manifest's name in a pack.
pub const FILE: &str = "grasp-pack.json";
const KEYS: [&str; 7] = [
    "format",
    "name",
    "version",
    "summary",
    "license",
    "languages",
    "grasp",
];
const LANGUAGES: [&str; 4] = ["python", "typescript", "rust", "go"];
/// The longest name, and the longest summary or licence.
const NAME: usize = 40;
const LINE: usize = 120;

/// `MAJOR.MINOR.PATCH`, of a pack or of grasp.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u64; 3]);

impl Version {
    pub fn parse(text: &str) -> Result<Version, String> {
        let number = |part: &str| {
            let digits = part.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| part.parse().ok()).flatten()
        };
        let parts: Option<Vec<u64>> = text.split('.').map(number).collect();
        let parts = parts.and_then(|p| <[u64; 3]>::try_from(p).ok());
        let wrong = || format!("`{text}` is no version like 1.2.0");
        parts.map(Version).ok_or_else(wrong)
    }

    /// The version of this grasp.
    pub fn of_grasp() -> Result<Version, String> {
        Version::parse(env!("CARGO_PKG_VERSION"))
    }

    /// Whether this is one that `range` allows: `>=0.2.0`, or `>=0.2.0, <0.4.0`.
    fn within(self, range: &str) -> Result<bool, String> {
        range.split(',').map(str::trim).try_fold(true, |ok, part| {
            if let Some(least) = part.strip_prefix(">=") {
                Ok(ok && self >= Version::parse(least.trim())?)
            } else if let Some(end) = part.strip_prefix('<') {
                Ok(ok && self < Version::parse(end.trim())?)
            } else {
                Err(format!("`{part}` is no range like >=0.2.0 or <0.4.0"))
            }
        })
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

pub struct Manifest {
    pub name: String,
    pub version: Version,
    pub summary: String,
    pub languages: Vec<String>,
}

/// A character that is there without being seen, or that moves what is around it. An agent
/// reads it all the same.
pub fn is_hidden(c: char) -> bool {
    (c.is_control() && c != '\n' && c != '\t')
        || matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}')
        || matches!(c, '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
}

/// An object in the format this grasp knows, `format` 1, before anything else in it is looked at.
pub fn formatted(text: &str) -> Result<Value, String> {
    let value = parse(text)?;
    if value.get("format") != Some(&Value::Num(1.0)) {
        return Err("`format` is not 1, the only one this grasp knows".into());
    }
    Ok(value)
}

/// Nothing in it but `keys`, each once: a slip is not passed over.
pub fn only(value: &Value, keys: &[&str]) -> Result<(), String> {
    let entries = value.as_obj().ok_or("it is not an object")?;
    for (i, (key, _)) in entries.iter().enumerate() {
        if !keys.contains(&key.as_str()) {
            return Err(format!("there is no key `{key}`, only {}", keys.join(", ")));
        }
        if entries[..i].iter().any(|(k, _)| k == key) {
            return Err(format!("`{key}` is there twice"));
        }
    }
    Ok(())
}

/// The text under `key`: one line, all of it visible.
pub fn line(value: &Value, key: &str) -> Result<String, String> {
    let text = value.get(key).and_then(Value::as_str);
    let text = text.ok_or_else(|| format!("`{key}` is missing, or is not text"))?;
    if text.trim().is_empty() || text.contains(['\n', '\t']) || text.chars().any(is_hidden) {
        return Err(format!("`{key}` has to be one line of plain text"));
    }
    Ok(text.to_string())
}

pub fn languages(value: &Value) -> Result<Vec<String>, String> {
    let all = value.get("languages").and_then(Value::as_arr);
    let known = |l: &Value| {
        l.as_str()
            .filter(|l| LANGUAGES.contains(l))
            .map(String::from)
    };
    let all: Option<Vec<String>> = all.and_then(|all| all.iter().map(known).collect());
    all.filter(|all| !all.is_empty())
        .ok_or_else(|| format!("`languages` lists some of {}", LANGUAGES.join(", ")))
}

/// A pack's name is part of paths and of the names of its rules.
pub fn check_name(name: &str) -> Result<(), String> {
    let part = |p: &str| {
        let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
        !p.is_empty() && p.bytes().all(plain)
    };
    let starts = name.starts_with(|c: char| c.is_ascii_lowercase());
    if !starts || name.len() > NAME || !name.split('-').all(part) {
        return Err(format!(
            "`{name}` is no name for a pack: it takes small letters, digits and single hyphens"
        ));
    }
    if name == "base" || crate::packs::find(name).is_some() {
        return Err(format!("grasp has a pack of its own called `{name}`"));
    }
    Ok(())
}

impl Manifest {
    /// What `text` says, if it is for `grasp`.
    pub fn read(text: &str, grasp: Version) -> Result<Manifest, String> {
        let value = formatted(text)?;
        // First: a pack for another version may have keys that this one does not know.
        let range = line(&value, "grasp")?;
        if !grasp.within(&range)? {
            return Err(format!("it is for grasp {range}, and this is {grasp}"));
        }
        only(&value, &KEYS)?;
        let name = line(&value, "name")?;
        check_name(&name)?;
        let summary = line(&value, "summary")?;
        if summary.len() > LINE || line(&value, "license")?.len() > LINE {
            return Err(format!(
                "`summary` and `license` take up to {LINE} characters"
            ));
        }
        Ok(Manifest {
            name,
            version: Version::parse(&line(&value, "version")?)?,
            summary,
            languages: languages(&value)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(change: (&str, &str)) -> Result<Manifest, String> {
        let text = r#"{"format": 1, "name": "web-app", "version": "1.2.0", "summary": "S",
            "license": "MIT", "languages": ["python"], "grasp": ">=0.2.0, <0.4.0"}"#;
        assert!(text.contains(change.0), "{}", change.0);
        let grasp = Version::parse("0.3.9").expect("a version");
        Manifest::read(&text.replacen(change.0, change.1, 1), grasp)
    }

    #[test]
    fn a_manifest_says_what_a_pack_is() {
        let m = read(("", "")).expect("it is valid");
        assert_eq!((m.name.as_str(), m.summary.as_str()), ("web-app", "S"));
        assert_eq!(m.version.to_string(), "1.2.0");
        assert_eq!(m.languages, ["python"]);
    }

    #[test]
    fn a_wrong_manifest_is_refused() {
        for (old, new, says) in [
            ("\"format\": 1", "\"format\": 2", "`format` is not 1"),
            ("<0.4.0", "<0.3.0", "it is for grasp >=0.2.0, <0.3.0"),
            ("<0.4.0", "~0.4", "no range"),
            ("1.2.0", "1.2", "no version"),
            ("1.2.0", "1.2.+3", "no version"),
            ("web-app", "../web", "no name"),
            ("web-app", "web--app", "no name"),
            ("web-app", "security", "a pack of its own"),
            ("\"S\"", "\"S\\u001b[2J\"", "one line of plain text"),
            ("\"S\"", "\"S\\u202e\"", "one line of plain text"),
            ("\"python\"", "\"perl\"", "`languages`"),
            ("\"license\"", "\"licence\"", "there is no key `licence`"),
            ("\"license\"", "\"name\"", "`name` is there twice"),
        ] {
            let e = read((old, new)).map(|m| m.name).expect_err(new);
            assert!(e.contains(says), "{new}: {e}");
        }
    }
}
