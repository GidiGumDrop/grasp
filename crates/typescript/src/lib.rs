//! TypeScript / JavaScript source to grasp IR, with tree-sitter (docs/schema.md).

mod walk;

use grasp_ir::{Ir, Want};
use tree_sitter::{Node, Parser};

thread_local! {
    static TS_PARSER: std::cell::RefCell<Option<Parser>> = const { std::cell::RefCell::new(None) };
    static TSX_PARSER: std::cell::RefCell<Option<Parser>> = const { std::cell::RefCell::new(None) };
}

pub fn is_source(path: &str) -> bool {
    [".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs"]
        .iter()
        .any(|ext| path.ends_with(ext))
}

/// Module name: path without extension; `dir/index.ts` becomes `dir`.
pub fn module_name(path: &str) -> String {
    let mut base = path;
    for ext in [".tsx", ".ts", ".mts", ".cts", ".jsx", ".js", ".mjs", ".cjs"] {
        if let Some(s) = path.strip_suffix(ext) {
            base = s;
            break;
        }
    }
    if let Some(dir) = base.strip_suffix("/index")
        && !dir.is_empty()
    {
        return dir.to_string();
    }
    base.to_string()
}

fn tree(path: &str, source: &[u8]) -> Result<tree_sitter::Tree, String> {
    let tsx = path.ends_with(".tsx") || path.ends_with(".jsx");
    let cell = if tsx { &TSX_PARSER } else { &TS_PARSER };
    cell.with_borrow_mut(|slot| {
        if slot.is_none() {
            let mut p = Parser::new();
            let lang = if tsx {
                tree_sitter_typescript::LANGUAGE_TSX.into()
            } else {
                tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()
            };
            p.set_language(&lang).map_err(|e| e.to_string())?;
            *slot = Some(p);
        }
        slot.as_mut()
            .and_then(|p| p.parse(source, None))
            .ok_or_else(|| "the parser gave up".to_string())
    })
}

pub fn parse(path: &str, source: &[u8]) -> Ir {
    parse_with(path, source, Want::ALL)
}

pub fn parse_with(path: &str, source: &[u8], want: Want) -> Ir {
    let module = module_name(path);
    let fail = |e: String| Ir {
        path: path.into(),
        module: module.clone(),
        error: Some(e),
        lang: "typescript",
        ..Default::default()
    };
    let Ok(text) = std::str::from_utf8(source) else {
        return fail("SyntaxError: the file is not UTF-8".into());
    };
    let t = match tree(path, source) {
        Ok(t) => t,
        Err(e) => return fail(e),
    };
    if t.root_node().has_error() {
        return fail(format!(
            "SyntaxError: line {}",
            grasp_syntax::first_error(t.root_node())
        ));
    }
    let mut ir = grasp_syntax::deep(|| walk::Walk::run(path, &module, text, t.root_node(), want));
    let newlines = source.iter().filter(|&&c| c == b'\n').count();
    ir.lines = (newlines + usize::from(!source.is_empty() && !source.ends_with(b"\n"))) as u32;
    ir
}

pub fn parse_many(files: &[(String, Vec<u8>)]) -> Vec<Ir> {
    parse_many_with(files, Want::ALL)
}

pub fn parse_many_with(files: &[(String, Vec<u8>)], want: Want) -> Vec<Ir> {
    grasp_syntax::par_map(files, |(p, s)| parse_with(p, s, want))
}

pub fn definition(source: &[u8], path: &str, line: usize) -> Option<(usize, usize)> {
    let t = tree(path, source).ok()?;
    let mut c = t.root_node().walk();
    let mut todo = vec![t.root_node()];
    while let Some(n) = todo.pop() {
        let item = matches!(
            n.kind(),
            "function_declaration"
                | "method_definition"
                | "class_declaration"
                | "interface_declaration"
                | "type_alias_declaration"
                | "enum_declaration"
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
