//! Go source to grasp IR, with tree-sitter (docs/schema.md).

mod walk;

use grasp_ir::{Ir, Want};
use tree_sitter::{Node, Parser};

thread_local! {
    static PARSER: std::cell::RefCell<Option<Parser>> = const { std::cell::RefCell::new(None) };
}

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

fn tree(source: &[u8]) -> Result<tree_sitter::Tree, String> {
    PARSER.with_borrow_mut(|slot| {
        if slot.is_none() {
            let mut p = Parser::new();
            p.set_language(&tree_sitter_go::LANGUAGE.into())
                .map_err(|e| e.to_string())?;
            *slot = Some(p);
        }
        slot.as_mut()
            .and_then(|p| p.parse(source, None))
            .ok_or_else(|| "the parser gave up".to_string())
    })
}

pub fn parse(path: &str, module: &str, source: &[u8]) -> Ir {
    parse_with(path, module, source, Want::ALL)
}

pub fn parse_with(path: &str, module: &str, source: &[u8], want: Want) -> Ir {
    let fail = |e: String| Ir {
        path: path.into(),
        module: module.into(),
        error: Some(e),
        lang: "go",
        ..Default::default()
    };
    let Ok(text) = std::str::from_utf8(source) else {
        return fail("SyntaxError: the file is not UTF-8".into());
    };
    let t = match tree(source) {
        Ok(t) => t,
        Err(e) => return fail(e),
    };
    if t.root_node().has_error() {
        return fail(format!(
            "SyntaxError: line {}",
            grasp_syntax::first_error(t.root_node())
        ));
    }
    let mut ir = grasp_syntax::deep(|| walk::Walk::run(path, module, text, t.root_node(), want));
    let newlines = source.iter().filter(|&&c| c == b'\n').count();
    ir.lines = (newlines + usize::from(!source.is_empty() && !source.ends_with(b"\n"))) as u32;
    ir
}

pub fn parse_many(files: &[(String, String, Vec<u8>)]) -> Vec<Ir> {
    parse_many_with(files, Want::ALL)
}

pub fn parse_many_with(files: &[(String, String, Vec<u8>)], want: Want) -> Vec<Ir> {
    grasp_syntax::par_map(files, |(p, m, s)| parse_with(p, m, s, want))
}

pub fn definition(source: &[u8], line: usize) -> Option<(usize, usize)> {
    let t = tree(source).ok()?;
    let mut c = t.root_node().walk();
    let mut todo = vec![t.root_node()];
    while let Some(n) = todo.pop() {
        let item = matches!(
            n.kind(),
            "function_declaration" | "method_declaration" | "type_declaration"
        );
        if item && n.start_position().row + 1 == line {
            return Some((line, n.end_position().row + 1));
        }
        if n.start_position().row < line && n.end_position().row + 1 >= line {
            let kids: Vec<Node> = n.children(&mut c).collect();
            todo.extend(kids.into_iter().rev());
        }
    }
    None
}
