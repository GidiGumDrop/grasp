//! Which packages come from outside. A Go import names one of the module itself as it does any
//! other, by its whole path.

use crate::once::Table;
use std::collections::BTreeSet;

/// `outside`, each a module with a package it imports, without the packages of this codebase.
/// `local` are the imports in Go of what is called as a package here: the module, the package and
/// the name. `files` are the Go packages, each with a file of it.
pub(super) fn from_outside(mut outside: Table, local: &Table, files: &Table) -> Table {
    // A `go.mod` says what they are called. Without one it is their directory, which may well be
    // `net/http` and is not what an import of that means.
    let named = files.iter().filter(|r| {
        let dir = r[1].rsplit_once('/').map_or("", |(dir, _)| dir);
        r[0] != dir
    });
    let named: BTreeSet<&str> = named.map(|r| &*r[0]).collect();
    let ours = local.iter().filter(|r| {
        let (module, package, name) = (&*r[0], &*r[1], &*r[2]);
        name.starts_with(package) && (named.contains(name) || !named.contains(module))
    });
    let ours: BTreeSet<(&str, &str)> = ours.map(|r| (&*r[0], &*r[1])).collect();
    outside.retain(|r| !ours.contains(&(&*r[0], &*r[1])));
    outside
}
