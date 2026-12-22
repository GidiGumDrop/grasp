//! Go source to grasp IR (docs/schema.md).

mod parse;
mod walk;

use grasp_ir::{Ir, Numbered, Want};
use parse::Kind;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct GoModule {
    pub dir: String,
    pub path: String,
}

/// Parse a `go.mod` file for its `module <path>` declaration.
pub fn module_of(manifest_path: &str, text: &str) -> Option<GoModule> {
    let dir = manifest_path
        .rsplit_once('/')
        .map_or("", |(d, _)| d)
        .to_string();
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("module ") {
            let path = rest.trim().trim_matches('"').to_string();
            if !path.is_empty() {
                return Some(GoModule { dir, path });
            }
        }
    }
    None
}

/// The Go package import path for a `.go` file given any discovered `go.mod` files.
pub fn package_name(path: &str, mods: &[GoModule]) -> String {
    let dir = path.rsplit_once('/').map_or("", |(d, _)| d);
    let best = mods
        .iter()
        .filter(|m| m.dir.is_empty() || dir == m.dir || dir.starts_with(&format!("{}/", m.dir)))
        .max_by_key(|m| m.dir.len());
    match best {
        Some(m) => {
            let rel = if m.dir.is_empty() {
                dir
            } else {
                dir.strip_prefix(&m.dir)
                    .unwrap_or(dir)
                    .trim_start_matches('/')
            };
            if rel.is_empty() {
                m.path.clone()
            } else {
                format!("{}/{rel}", m.path)
            }
        }
        None if dir.is_empty() => "main".into(),
        None => dir.to_string(),
    }
}

pub fn parse(path: &str, module: &str, source: &[u8]) -> Ir {
    parse_with(path, module, source, Want::ALL)
}

pub fn parse_with(path: &str, module: &str, source: &[u8], want: Want) -> Ir {
    read(path, module, source, want).text()
}

/// The same with its names in a table.
pub fn read(path: &str, module: &str, source: &[u8], want: Want) -> Numbered {
    let fail = |e: String| Numbered::empty(path, module, "go", Some(e));
    let Ok(text) = std::str::from_utf8(source) else {
        return fail("SyntaxError: the file is not UTF-8".into());
    };
    let tree = match parse::parse(text) {
        Ok(t) => t,
        Err(line) => return fail(format!("SyntaxError: line {line}")),
    };
    let file = Numbered::empty(path, module, "go", None);
    let mut file = grasp_syntax::deep(|| walk::Walk::run(file, text, tree.root(), want));
    if want.has(Want::NAMES) {
        grasp_syntax::mention::note(&mut file, text, tree.comments(0, u32::MAX));
    }
    file.ir.lines = tree.line_count();
    file
}

pub fn parse_many(files: &[(String, String, Vec<u8>)]) -> Vec<Ir> {
    parse_many_with(files, Want::ALL)
}

pub fn parse_many_with(files: &[(String, String, Vec<u8>)], want: Want) -> Vec<Ir> {
    grasp_syntax::par_map(files, |(p, m, s)| parse_with(p, m, s, want))
}

/// The lines of the function, method or type that starts on `line`: (first, last).
pub fn definition(source: &[u8], line: usize) -> Option<(usize, usize)> {
    let tree = parse::parse(std::str::from_utf8(source).ok()?).ok()?;
    let mut todo = vec![tree.root()];
    while let Some(n) = todo.pop() {
        let (first, last) = (n.line() as usize, n.end_line() as usize);
        if first == line && matches!(n.kind(), Kind::Function | Kind::Method | Kind::TypeSpec) {
            return Some((line, last));
        }
        if n.kind() == Kind::SourceFile || first <= line && last >= line {
            todo.extend(n.children());
        }
    }
    None
}
