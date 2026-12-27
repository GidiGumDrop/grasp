//! Which packages come from outside. A Go import names one of the module itself as it does any
//! other, by its whole path.

use crate::once::Table;
use std::collections::BTreeSet;

/// `outside`, each a module with a package it imports, without the packages of this codebase.
/// `imports` are those in Go: the module, the package and all of the name. `files` are the Go
/// packages here, each with a file of it.
pub(super) fn from_outside(mut outside: Table, imports: &Table, files: &Table) -> Table {
    let here: BTreeSet<&str> = files.iter().map(|r| &*r[0]).collect();
    // A `go.mod` says what they are called. Without one it is their directory, which may well be
    // `net/http` and is not what an import of that means.
    let named = files.iter().filter(|r| {
        let dir = r[1].rsplit_once('/').map_or("", |(dir, _)| dir);
        r[0] != dir
    });
    let named: BTreeSet<&str> = named.map(|r| &*r[0]).collect();
    let ours = |module: &str, name: &str| {
        let beside = !named.contains(module) && name.split('/').next() == module.split('/').next();
        here.contains(name) && (named.contains(name) || beside)
    };
    // What a host has several modules in can be ours in part. Then it is as any other.
    let (mut all, mut not) = (BTreeSet::new(), BTreeSet::new());
    for r in imports.iter().filter(|r| r[2].starts_with(&*r[1])) {
        all.insert((&*r[0], &*r[1]));
        if !ours(&r[0], &r[2]) {
            not.insert(&*r[1]);
        }
    }
    outside.retain(|r| !all.contains(&(&*r[0], &*r[1])) || not.contains(&*r[1]));
    outside
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The packages that `imports`, each `module package name`, leave as from outside, where
    /// `files` are `package file`.
    fn left(imports: &[&str], files: &[&str]) -> Vec<String> {
        let table = |rows: &[&str]| -> Table {
            let row = |r: &&str| r.split(' ').map(String::from).collect();
            rows.iter().map(row).collect()
        };
        let imports = table(imports);
        let outside = imports.iter().map(|r| r[..2].to_vec()).collect();
        let left = from_outside(outside, &imports, &table(files));
        left.into_iter().map(|mut r| r.remove(1)).collect()
    }

    #[test]
    fn what_a_go_mod_names_is_ours() {
        let files = ["shop/a a/x.go", "shop/b b/x.go"];
        assert_eq!(
            left(&["shop/a shop/b shop/b", "shop/a os os"], &files),
            ["os"]
        );
        // The module `shop` in a directory called so.
        let files = ["shop/a shop/a/x.go", "shop/b shop/b/x.go"];
        assert_eq!(left(&["shop/a shop/b shop/b"], &files), [""; 0]);
    }

    #[test]
    fn a_directory_called_like_a_package_is_not_the_package() {
        let import = "service/a net/http net/http";
        for module in ["service/a a/x.go", "service/a service/a/x.go"] {
            assert_eq!(
                left(&[import], &[module, "net/http net/http/x.go"]),
                ["net/http"]
            );
        }
    }

    #[test]
    fn a_package_that_is_ours_in_part_is_from_outside() {
        let host = "example.org/platform";
        let files = [
            "example.org/platform/shop/a a/x.go",
            "example.org/platform/shop/b b/x.go",
        ];
        let import = |name: &str| format!("{host}/shop/a {host} {host}/{name}");
        let (own, other) = (import("shop/b"), import("sdk"));
        assert_eq!(left(&[&own], &files), [""; 0]);
        assert_eq!(left(&[&own, &other], &files), [host, host]);
    }
}
