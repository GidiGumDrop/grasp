//! Names this build by what it was made from, so that what one copy of grasp saved can be used
//! by the same grasp on another machine, and by no other. Also lists the files of the rule packs
//! that `grasp init` installs, to be compiled in.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        let name = e.file_name();
        if p.is_dir() {
            // Tests are no part of the binary, but the rule pack of that name is.
            let pack = dir.ends_with("packs");
            if pack || (name != "tests" && name != "target" && name != "examples") {
                sources(&p, out);
            }
        } else {
            out.push(p);
        }
    }
}

/// `(pack, path in the rules directory, text)` of every file under `packs/`, as Rust source.
fn pack_table(files: &[PathBuf]) -> String {
    let here = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let mut out = String::from("&[\n");
    for f in files {
        let Ok(inside) = f.strip_prefix("../core/packs") else {
            continue;
        };
        let inside = inside.to_string_lossy().replace('\\', "/");
        if let Some((pack, rest)) = inside.split_once('/') {
            let text = format!("{here}/packs/{inside}");
            out.push_str(&format!("({pack:?}, {rest:?}, include_str!({text:?})),\n"));
        }
    }
    out + "]"
}

fn main() {
    let crates = Path::new("..");
    let mut files = vec![];
    sources(crates, &mut files);
    files.push("../../Cargo.toml".into());
    files.push("../../Cargo.lock".into());
    files.sort();
    let mut h = Sha256::new();
    let target = std::env::var("TARGET").unwrap_or_default();
    for part in [env!("CARGO_PKG_VERSION"), &target] {
        h.update(part);
        h.update([0]);
    }
    for f in &files {
        let content = std::fs::read(f).unwrap_or_default();
        h.update(f.to_string_lossy().as_bytes());
        h.update((content.len() as u64).to_le_bytes());
        h.update(content);
        println!("cargo::rerun-if-changed={}", f.display());
    }
    // For files that are new.
    println!("cargo::rerun-if-changed=..");
    let name: String = h.finalize()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    println!("cargo::rustc-env=GRASP_BUILD={name}");
    let out = std::env::var("OUT_DIR").unwrap_or_default();
    let table = Path::new(&out).join("packs.rs");
    if let Err(e) = std::fs::write(&table, pack_table(&files)) {
        println!("cargo::error=cannot write {}: {e}", table.display());
    }
}
