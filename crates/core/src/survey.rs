//! What a repository is made of, as far as `grasp init` needs to know: its languages, what in it
//! is not its own code, the packages it uses and the tools that check it already.

use crate::glob::literal;
use crate::program::is_manifest;
use crate::source;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Default, PartialEq)]
pub struct Survey {
    /// Each language with how many files are in it, the most used first.
    pub langs: Vec<(&'static str, usize)>,
    /// Globs for what is not the project's own code: vendored or built.
    pub exclude: Vec<String>,
    /// Which of the packages that packs ask for are in use.
    pub uses: BTreeSet<&'static str>,
    pub linters: Vec<&'static str>,
    /// How many of the TypeScript files are JavaScript.
    pub javascript: usize,
}

impl Survey {
    /// The languages as people name them, JavaScript apart, the most used first.
    pub fn written_in(&self) -> Vec<(&str, usize)> {
        let mut out: Vec<(&str, usize)> = vec![];
        for &(lang, n) in &self.langs {
            let js = if lang == "typescript" {
                self.javascript
            } else {
                0
            };
            out.push((crate::style::language(lang), n - js));
            out.push(("JavaScript", js));
        }
        out.retain(|(_, n)| *n > 0);
        out.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        out
    }
}

/// Directories for code that comes from elsewhere or is written by a tool.
const NOT_OWN: [&str; 7] = [
    "vendor",
    "vendored",
    "third_party",
    "third-party",
    "__generated__",
    "site-packages",
    "bower_components",
];

/// A linter, and the files that say it is in use, with a text that has to be in them.
const LINTERS: [(&str, &[(&str, &str)]); 9] = [
    (
        "ruff",
        &[
            ("ruff.toml", ""),
            (".ruff.toml", ""),
            ("pyproject.toml", "[tool.ruff"),
        ],
    ),
    (
        "mypy",
        &[("mypy.ini", ""), ("pyproject.toml", "[tool.mypy")],
    ),
    (
        "eslint",
        &[
            ("eslint.config.js", ""),
            ("eslint.config.mjs", ""),
            ("eslint.config.ts", ""),
            (".eslintrc", ""),
            (".eslintrc.js", ""),
            (".eslintrc.cjs", ""),
            (".eslintrc.json", ""),
        ],
    ),
    ("oxlint", &[(".oxlintrc.json", ""), ("oxlint.json", "")]),
    ("biome", &[("biome.json", ""), ("biome.jsonc", "")]),
    (
        "clippy",
        &[
            ("clippy.toml", ""),
            (".clippy.toml", ""),
            ("Cargo.toml", "clippy"),
        ],
    ),
    (
        "golangci-lint",
        &[(".golangci.yml", ""), (".golangci.yaml", "")],
    ),
    ("semgrep", &[(".semgrep.yml", ""), (".semgrep", "")]),
    ("ast-grep", &[("sgconfig.yml", "")]),
];

fn linters(root: &Path) -> Vec<&'static str> {
    let says = |&(file, text): &(&str, &str)| match text {
        "" => root.join(file).exists(),
        _ => std::fs::read_to_string(root.join(file)).is_ok_and(|t| t.contains(text)),
    };
    let used = LINTERS.iter().filter(|(_, signs)| signs.iter().any(says));
    used.map(|(name, _)| *name).collect()
}

/// The directories git leaves out that have source files in them, such as build output.
fn ignored(root: &Path, paths: &[&String]) -> Vec<String> {
    let args = [
        "ls-files",
        "-z",
        "--others",
        "--ignored",
        "--exclude-standard",
        "--directory",
    ];
    let listed = source::git(root, &args).unwrap_or_default();
    let listed = String::from_utf8_lossy(&listed);
    let dirs = listed.split('\0').filter(|d| d.ends_with('/'));
    let used = dirs.filter(|d| paths.iter().any(|p| p.starts_with(d)));
    used.map(str::to_string).collect()
}

/// The topmost directory of `path` that is not the project's own.
fn foreign(path: &str) -> Option<&str> {
    let mut at = 0;
    for part in path.split('/') {
        let end = at + part.len();
        if NOT_OWN.contains(&part) && end < path.len() {
            return Some(&path[..=end]);
        }
        at = end + 1;
    }
    None
}

/// Look at `root`. `packages` are those to look for in the manifests.
pub fn survey(root: &Path, packages: &[&'static str]) -> Survey {
    let stamps = source::stamps(root, &[]);
    let is_code = |p: &&String| !is_manifest(p) && !grasp_ir::is_component(p);
    let sources: Vec<&String> = stamps.keys().filter(is_code).collect();
    let mut out: BTreeSet<String> = ignored(root, &sources).into_iter().collect();
    out.extend(
        sources
            .iter()
            .filter_map(|p| foreign(p))
            .map(str::to_string),
    );
    let own = |p: &str| !out.iter().any(|d| p.starts_with(d.as_str()));
    let mut langs: BTreeMap<&str, usize> = BTreeMap::new();
    for p in sources.iter().filter(|p| own(p)) {
        *langs
            .entry(stamps[*p].lang.unwrap_or_default())
            .or_default() += 1;
    }
    let mut langs: Vec<(&str, usize)> = langs.into_iter().collect();
    langs.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let of_code = |p: &str| own(p) && grasp_ir::file_kind(p) == "code";
    let is_js = |p: &str| {
        [".js", ".jsx", ".mjs", ".cjs"]
            .iter()
            .any(|e| p.ends_with(e))
    };
    let javascript = sources.iter().filter(|p| own(p) && is_js(p)).count();
    let manifests = stamps.keys().filter(|p| is_manifest(p) && of_code(p));
    let manifests: Vec<String> = manifests
        .map(|p| String::from_utf8_lossy(&source::read(root, p).unwrap_or_default()).into_owned())
        .collect();
    let uses = packages.iter().copied();
    Survey {
        langs,
        javascript,
        uses: uses
            .filter(|u| manifests.iter().any(|m| m.contains(u)))
            .collect(),
        exclude: out.into_iter().map(|d| literal(&d) + "*").collect(),
        linters: linters(root),
    }
}

#[cfg(test)]
mod tests {
    use super::foreign;

    #[test]
    fn vendored_code_is_found_by_its_directory() {
        assert_eq!(foreign("a/vendor/b/vendor/c.go"), Some("a/vendor/"));
        assert_eq!(foreign("src/vendor.py"), None);
        assert_eq!(foreign("src/a.py"), None);
    }
}
