//! Module names: the crate's name, then the module path, as Rust code writes them, so a file's
//! symbols read `grasp_link.resolve.Linker.lookup`.

/// A crate as module names need it: its directory (empty at the root, else ending in `/`), its
/// name, and the directory of its root file (`src`, unless `[lib] path` says otherwise).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Crate {
    pub dir: String,
    pub name: String,
    pub src: String,
}

/// The library crate a Cargo.toml describes, at `path`: named `[lib] name`, else `[package]
/// name` with `-` read as `_`. None for a manifest without a package, such as a workspace's.
///
/// Reads only `name` and `[lib] path`, as `key = "value"` lines inside their tables; that is how
/// manifests write them.
pub fn crate_of(path: &str, manifest: &str) -> Option<Crate> {
    let (mut table, mut package, mut lib, mut lib_path) = (String::new(), None, None, None);
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            table = line.trim_matches(['[', ']', ' ']).to_string();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value
            .split('#')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('"');
        match (table.as_str(), key.trim()) {
            ("package", "name") => package = Some(value.to_string()),
            ("lib", "name") => lib = Some(value.to_string()),
            ("lib", "path") => lib_path = Some(value.to_string()),
            _ => {}
        }
    }
    let dir = path.strip_suffix("Cargo.toml")?.to_string();
    let src = lib_path
        .and_then(|p| p.rsplit_once('/').map(|(d, _)| d.to_string()))
        .unwrap_or_else(|| "src".into());
    Some(Crate {
        dir,
        name: lib.or(package)?.replace('-', "_"),
        src,
    })
}

/// The module a Rust file is, given every crate as (its directory, with `/` at the end or empty
/// at the root, and its name):
/// - `src/lib.rs` is the crate, `src/a/b.rs` and `src/a/b/mod.rs` are `crate.a.b`;
/// - `src/main.rs` is `crate.main`, `src/bin/x.rs` is `crate.bin.x`;
/// - files in `tests/`, `examples/` and `benches/` are `crate.tests.x` and so on, since Cargo
///   builds each as a crate named after its file, and those names repeat across packages.
///
/// A file in no crate is named by its path. Returns the module and its crate's root module, the
/// one `crate::` names: the crate, or the binary, test, example or bench the file belongs to.
pub fn module_name(path: &str, crates: &[Crate]) -> (String, String) {
    let found = crates
        .iter()
        .filter(|c| path.starts_with(c.dir.as_str()))
        .max_by_key(|c| c.dir.len());
    let (rel, name) = match found {
        Some(c) => (&path[c.dir.len()..], Some(c.name.as_str())),
        None => (path, None),
    };
    let rel = rel.strip_suffix(".rs").unwrap_or(rel);
    // The root file's directory reads as `src`.
    let rel = match found.and_then(|c| rel.strip_prefix(&format!("{}/", c.src))) {
        Some(rest) if found.is_some_and(|c| c.src != "src") => format!("src/{rest}"),
        _ => rel.to_string(),
    };
    let mut parts: Vec<&str> = rel.split('/').collect();
    if parts.len() > 1 && parts.last() == Some(&"mod") {
        parts.pop();
    }
    // How many parts, after the crate's name, make the root module.
    let (parts, root): (Vec<&str>, usize) = match (name, parts.as_slice()) {
        (Some(_), ["src", "lib"]) => (vec![], 0),
        (Some(_), ["src", "main", ..]) => (parts[1..].to_vec(), 1),
        (Some(_), ["src", "bin", ..]) => (parts[1..].to_vec(), 2),
        (Some(_), ["src", rest @ ..]) => (rest.to_vec(), 0),
        (Some(_), [dir, ..]) if matches!(*dir, "tests" | "examples" | "benches") => {
            (parts.clone(), 2)
        }
        (Some(_), _) => (parts.clone(), 0),
        (None, _) => (parts.clone(), parts.len()),
    };
    let all: Vec<&str> = name.into_iter().chain(parts.iter().copied()).collect();
    let skip = usize::from(name.is_some());
    let module = all.join(".");
    let root = all[..(skip + root).min(all.len())].join(".");
    (module, root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_are_named_as_rust_names_them() {
        let c = |dir: &str, name: &str, src: &str| Crate {
            dir: dir.into(),
            name: name.into(),
            src: src.into(),
        };
        let crates = vec![
            c("crates/link/", "grasp_link", "src"),
            c("", "root", "src"),
            c("vendor/ts/", "ts", "bindings/rust"),
        ];
        let m = |p: &str| module_name(p, &crates).0;
        let r = |p: &str| module_name(p, &crates).1;
        assert_eq!(m("crates/link/src/lib.rs"), "grasp_link");
        assert_eq!(m("crates/link/src/resolve.rs"), "grasp_link.resolve");
        assert_eq!(m("crates/link/src/a/mod.rs"), "grasp_link.a");
        assert_eq!(m("crates/link/src/a/b.rs"), "grasp_link.a.b");
        assert_eq!(m("crates/link/src/main.rs"), "grasp_link.main");
        assert_eq!(m("crates/link/src/bin/x.rs"), "grasp_link.bin.x");
        assert_eq!(m("crates/link/tests/it.rs"), "grasp_link.tests.it");
        assert_eq!(
            m("crates/link/examples/demo.rs"),
            "grasp_link.examples.demo"
        );
        assert_eq!(m("build.rs"), "root.build");
        assert_eq!(module_name("x/y.rs", &[]), ("x.y".into(), "x.y".into()));
        assert_eq!(r("crates/link/src/a/b.rs"), "grasp_link");
        assert_eq!(r("crates/link/src/main.rs"), "grasp_link.main");
        assert_eq!(r("crates/link/src/bin/x.rs"), "grasp_link.bin.x");
        assert_eq!(r("crates/link/tests/it.rs"), "grasp_link.tests.it");
        assert_eq!(r("crates/link/tests/it/mod.rs"), "grasp_link.tests.it");
        assert_eq!(m("vendor/ts/bindings/rust/lib.rs"), "ts");
        assert_eq!(m("vendor/ts/bindings/rust/build.rs"), "ts.build");
    }

    #[test]
    fn crate_names() {
        let name = |m: &str| crate_of("a/Cargo.toml", m).map(|c| c.name);
        let m = "[package]\nname = \"grasp-link\" # x\nversion = \"1\"\n\n[dependencies]\nname = \"no\"\n";
        assert_eq!(name(m).as_deref(), Some("grasp_link"));
        assert_eq!(
            name("[package]\nname = \"a\"\n[lib]\nname = \"b_c\"\n").as_deref(),
            Some("b_c")
        );
        assert_eq!(name("[workspace]\nmembers = []\n"), None);
        let c = crate_of(
            "x/Cargo.toml",
            "[package]\nname = \"t\"\n[lib]\npath = \"bindings/rust/lib.rs\"\n",
        );
        assert_eq!(
            c.map(|c| (c.dir, c.src)),
            Some(("x/".into(), "bindings/rust".into()))
        );
    }
}
