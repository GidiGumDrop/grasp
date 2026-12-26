//! TypeScript / JavaScript source to grasp IR (docs/schema.md).

mod parse;
mod walk;

use grasp_ir::{Ir, Numbered, Want, is_component};
use grasp_syntax::tree::Tree;
use parse::Kind;

pub fn is_source(path: &str) -> bool {
    [".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs"]
        .iter()
        .any(|ext| path.ends_with(ext))
        || is_component(path)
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

/// The tree of a file, or the line of its first syntax error. In a `.ts` file `<T>x` is a cast;
/// in the others, those with plain JavaScript among them, `<` begins an element. A script without
/// an extension may be either, and has no elements.
fn tree<'s>(path: &str, text: &'s str) -> Result<Tree<'s, Kind>, u32> {
    let jsx = is_source(path)
        && ![".ts", ".mts", ".cts"]
            .iter()
            .any(|ext| path.ends_with(ext));
    parse::parse(text, jsx)
}

pub fn parse(path: &str, source: &[u8]) -> Ir {
    parse_with(path, source, Want::ALL)
}

pub fn parse_with(path: &str, source: &[u8], want: Want) -> Ir {
    read(path, source, want).text()
}

/// The same with its names in a table.
pub fn read(path: &str, source: &[u8], want: Want) -> Numbered {
    let empty = |error| Numbered::empty(path, &module_name(path), "typescript", error);
    // Its script and its template use what other files define. The rest of it is not read.
    if is_component(path) {
        let mut file = empty(None);
        let text = String::from_utf8_lossy(source);
        if want.has(Want::NAMES) {
            grasp_syntax::mention::note(&mut file, &text, &[]);
        }
        file.ir.lines = text.lines().count() as u32;
        return file;
    }
    let fail = |e: String| empty(Some(e));
    let Ok(text) = std::str::from_utf8(source) else {
        return fail("SyntaxError: the file is not UTF-8".into());
    };
    let t = match tree(path, text) {
        Ok(t) => t,
        Err(line) => return fail(format!("SyntaxError: line {line}")),
    };
    let file = empty(None);
    let mut file = grasp_syntax::deep(|| walk::Walk::run(file, text, t.root(), want));
    if want.has(Want::NAMES) {
        grasp_syntax::mention::note(&mut file, text, t.comments(0, u32::MAX));
    }
    file.ir.lines = t.line_count();
    file.ir.shebang = grasp_ir::shebang(source);
    file
}

pub fn parse_many(files: &[(String, Vec<u8>)]) -> Vec<Ir> {
    parse_many_with(files, Want::ALL)
}

pub fn parse_many_with(files: &[(String, Vec<u8>)], want: Want) -> Vec<Ir> {
    grasp_syntax::par_map(files, |(p, s)| parse_with(p, s, want))
}

pub fn definition(source: &[u8], path: &str, line: usize) -> Option<(usize, usize)> {
    if is_component(path) {
        return None;
    }
    let t = tree(path, std::str::from_utf8(source).ok()?).ok()?;
    let mut todo = vec![t.root()];
    while let Some(n) = todo.pop() {
        let item = matches!(
            n.kind(),
            Kind::Function
                | Kind::Method
                | Kind::Class
                | Kind::Interface
                | Kind::TypeAlias
                | Kind::Enum
        );
        let (first, last) = (n.line() as usize, n.end_line() as usize);
        if item && first == line {
            return Some((line, last));
        }
        if first <= line && last >= line {
            let kids: Vec<_> = n.children().collect();
            todo.extend(kids.into_iter().rev());
        }
    }
    None
}
