//! Where Python looks for modules: `app/api.py` in a project under `backend/` is `app.api` to
//! the code there, not `backend.app.api`.

use std::collections::{BTreeMap, BTreeSet};

/// The files that say a directory is a project of its own.
const PROJECT: [&str; 3] = ["pyproject.toml", "setup.cfg", "requirements.txt"];

/// Whether `path` marks its directory as a project. The requirements of tests or docs do not.
pub fn is_project_file(path: &str) -> bool {
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    let part = dir.rsplit('/').next().unwrap_or(dir);
    let aside = ["tests", "test", "docs", "doc", "examples", "scripts"].contains(&part);
    PROJECT.contains(&name) && !(name == "requirements.txt" && aside)
}

/// The directories, besides the top one, whose modules are named from there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Roots {
    /// The deepest first.
    dirs: Vec<String>,
    /// Packages that several projects have, such as `tests`: naming those from the project would
    /// make different modules one.
    shared: BTreeSet<String>,
}

impl Roots {
    /// Those of a tree with these project files and these source files.
    pub fn find<'a>(
        projects: impl IntoIterator<Item = &'a str>,
        sources: impl IntoIterator<Item = &'a str> + Clone,
    ) -> Roots {
        let mut dirs: BTreeSet<&str> = projects
            .into_iter()
            .filter_map(|p| Some(p.rsplit_once('/')?.0))
            .collect();
        for path in sources.clone() {
            // What is inside a package is imported through it.
            if let Some(dir) = path.strip_suffix("/__init__.py") {
                dirs.remove(dir);
            }
        }
        if dirs.is_empty() {
            return Roots::default();
        }
        let mut roots = Roots {
            dirs: dirs.into_iter().map(str::to_string).collect(),
            shared: BTreeSet::new(),
        };
        roots
            .dirs
            .sort_by_key(|d| std::cmp::Reverse(d.matches('/').count()));
        let mut tops: BTreeMap<String, usize> = BTreeMap::new();
        for path in sources.into_iter().filter(|p| p.ends_with(".py")) {
            let (root, rest) = roots.split(path);
            let name = named(rest);
            let top = name.split('.').next().unwrap_or_default();
            if *tops.entry(top.to_string()).or_insert(root) != root {
                roots.shared.insert(top.to_string());
            }
        }
        roots
    }

    /// The number of the project `path` is in, and its path there.
    fn split<'p>(&self, path: &'p str) -> (usize, &'p str) {
        let inside = |d: &String| path.strip_prefix(d.as_str())?.strip_prefix('/');
        let mut found = self.dirs.iter().enumerate();
        found
            .find_map(|(i, d)| Some((i, inside(d)?)))
            .unwrap_or((self.dirs.len(), path))
    }

    pub fn module_name(&self, path: &str) -> String {
        let name = named(self.split(path).1);
        let top = name.split('.').next().unwrap_or_default();
        match self.shared.contains(top) {
            true => named(path),
            false => name,
        }
    }
}

/// The module `path` is, seen from where the path starts.
fn named(path: &str) -> String {
    let mut parts: Vec<&str> = path
        .strip_suffix(".py")
        .unwrap_or(path)
        .split('/')
        .collect();
    if parts[0] == "src" && parts.len() > 1 {
        parts.remove(0);
    }
    if parts.last() == Some(&"__init__") && parts.len() > 1 {
        parts.pop();
    }
    parts.join(".")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_are_named_from_their_project() {
        let sources = [
            "backend/app/api.py",
            "backend/tests/a.py",
            "libs/sdk/src/sdk/__init__.py",
            "libs/sdk/tests/a.py",
            "pkg/__init__.py",
            "pkg/b.py",
            "src/c.py",
        ];
        let projects = [
            "backend/requirements.txt",
            "libs/sdk/pyproject.toml",
            "pkg/setup.cfg",
        ];
        let roots = Roots::find(projects, sources);
        assert_eq!(
            sources.map(|s| roots.module_name(s)),
            [
                "app.api",
                "backend.tests.a",
                "sdk",
                "libs.sdk.tests.a",
                "pkg",
                "pkg.b",
                "c"
            ]
        );
        assert_eq!(
            Roots::default().module_name("backend/app/api.py"),
            "backend.app.api"
        );
        assert!(!is_project_file("docs/requirements.txt") && is_project_file("pyproject.toml"));
    }
}
