//! Parses and links every .py file under a directory, timing each stage: `link_tree DIR`.

use grasp_link::{Linker, SCHEMA};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

const SKIP: [&str; 5] = [".venv", "venv", "node_modules", "__pycache__", ".git"];

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let (p, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
        if p.is_dir() {
            if !name.starts_with('.') && !SKIP.contains(&name.as_str()) {
                files(&p, out);
            }
        } else if name.ends_with(".py") {
            out.push(p);
        }
    }
}

fn main() {
    let root = PathBuf::from(std::env::args().nth(1).expect("usage: link_tree DIR"));
    let mut paths = vec![];
    files(&root, &mut paths);
    let sources: Vec<(String, Vec<u8>)> = paths
        .iter()
        .map(|p| {
            (
                p.strip_prefix(&root)
                    .unwrap_or(p)
                    .to_string_lossy()
                    .into_owned(),
                std::fs::read(p).unwrap_or_default(),
            )
        })
        .collect();
    let t = Instant::now();
    let irs: Vec<_> = grasp_python::parse_many(&sources)
        .into_iter()
        .map(Rc::new)
        .collect();
    println!(
        "parse {:.2}s, {} files",
        t.elapsed().as_secs_f64(),
        irs.len()
    );
    let t = Instant::now();
    let mut lk = Linker::new();
    lk.update(irs);
    println!("index {:.2}s", t.elapsed().as_secs_f64());
    let t = Instant::now();
    let wanted = SCHEMA.iter().map(|(p, _)| *p).collect();
    let facts = lk.facts(&wanted);
    println!(
        "facts {:.2}s, {} facts",
        t.elapsed().as_secs_f64(),
        facts.len()
    );
}
