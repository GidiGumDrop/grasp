//! Parses every .py file under a directory and reports the time taken: `parse_tree DIR`.

use std::path::{Path, PathBuf};
use std::time::Instant;

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        let name = e.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|x| x == "py") {
            out.push(p);
        }
    }
}

fn main() {
    let root = PathBuf::from(std::env::args().nth(1).expect("usage: parse_tree DIR"));
    let mut paths = vec![];
    files(&root, &mut paths);
    let sources: Vec<(String, Vec<u8>)> = paths
        .iter()
        .map(|p| {
            let rel = p
                .strip_prefix(&root)
                .unwrap_or(p)
                .to_string_lossy()
                .into_owned();
            (rel, std::fs::read(p).unwrap_or_default())
        })
        .collect();
    let t = Instant::now();
    let (mut errors, mut calls) = (0, 0);
    for ir in grasp_python::parse_many(&sources) {
        errors += usize::from(ir.error.is_some());
        calls += ir.calls.len();
    }
    let bytes: usize = sources.iter().map(|(_, s)| s.len()).sum();
    println!(
        "{} files, {} MB, {} errors, {} calls: {:.2}s",
        sources.len(),
        bytes / 1_000_000,
        errors,
        calls,
        t.elapsed().as_secs_f64()
    );
}
