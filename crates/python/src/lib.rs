//! Python source to grasp IR using tree-sitter-python.
//!
//! Known differences from CPython, each rare in real code:
//! - A source encoding that is neither UTF-8 nor a single-byte codec (`coding: shift_jis`,
//!   `coding: utf-16`): the file does not parse. See codecs.rs.
//! - Type parameter defaults (PEP 696, e.g. `class A[T = int]`) are not yet supported by
//!   upstream `tree-sitter-python` 0.25.
//! - CPython refuses more than tree-sitter's grammar does. check.rs and the lowering refuse
//!   known invalid forms.

mod ast;
mod check;
mod codecs;
mod extract;
mod lower;
mod semantics;
mod strings;
mod text;

pub use extract::{is_test_file, module_name};
use grasp_ir::{Ir, Want};
use lower::Lower;
use std::borrow::Cow;
use tree_sitter::{Node, Parser};

thread_local! {
    static PARSER: std::cell::RefCell<Option<Parser>> = const { std::cell::RefCell::new(None) };
}

fn tree(source: &[u8]) -> Result<tree_sitter::Tree, String> {
    let parsed = PARSER.with_borrow_mut(|slot| {
        if slot.is_none() {
            let mut p = Parser::new();
            p.set_language(&tree_sitter_python::LANGUAGE.into())
                .map_err(|e| e.to_string())?;
            *slot = Some(p);
        }
        Ok::<_, String>(slot.as_mut().and_then(|p| p.parse(source, None)))
    })?;
    let t = parsed.ok_or("the parser gave up")?;
    if t.root_node().has_error() {
        return Err(format!(
            "SyntaxError: line {}",
            grasp_syntax::first_error(t.root_node())
        ));
    }
    Ok(t)
}

fn comments(n: Node, out: &mut Vec<(usize, usize)>) {
    let mut c = n.walk();
    let mut stack = vec![n];
    while let Some(n) = stack.pop() {
        if n.kind() == "comment" {
            out.push((n.start_byte(), n.end_byte()));
            continue;
        }
        let kids: Vec<Node> = n.children(&mut c).collect();
        stack.extend(kids.into_iter().rev());
    }
}

/// A string annotation as `ast.parse(s, mode="eval")` reads it, or None where that fails.
fn snippet(s: &str) -> Option<ast::Expr> {
    if s.contains('\0') {
        return None;
    }
    // A first real line that is indented is an IndentationError.
    let first = s.lines().find(|l| {
        let t = l.trim_start_matches([' ', '\t', '\x0c']);
        !t.is_empty() && !t.starts_with('#')
    })?;
    if first.starts_with([' ', '\t']) {
        return None;
    }
    let t = tree(s.as_bytes()).ok()?;
    check::source(&t, s.as_bytes()).ok()?;
    let root = t.root_node();
    let mut c = root.walk();
    let stmts: Vec<Node> = root
        .named_children(&mut c)
        .filter(|n| n.kind() != "comment")
        .collect();
    let [stmt] = stmts.as_slice() else {
        return None;
    };
    // Its offsets are its own, not the file's: placed past the file, its calls are numbered 0.
    let lower = Lower::new(s.as_bytes(), SNIPPET);
    let e = match lower.statement(*stmt).ok()?.kind {
        ast::S::Expr(e) => e,
        _ => return None,
    };
    if matches!(
        e.kind,
        ast::E::Starred(_) | ast::E::NamedExpr(..) | ast::E::Yield(_) | ast::E::YieldFrom(_)
    ) {
        return None;
    }
    Some(e)
}

const SNIPPET: usize = 1 << 48;

fn lone_cr(source: &[u8]) -> Vec<u8> {
    let mut out = source.to_vec();
    for i in 0..out.len() {
        if out[i] == b'\r' && out.get(i + 1) != Some(&b'\n') {
            out[i] = b'\n';
        }
    }
    out
}

/// Many files' IRs, in their order, parsed on every core.
pub fn parse_many(files: &[(String, Vec<u8>)]) -> Vec<Ir> {
    parse_many_with(files, Want::ALL)
}

/// Many files' IRs, extracting only the optional semantic facts in `want`.
pub fn parse_many_with(files: &[(String, Vec<u8>)], want: Want) -> Vec<Ir> {
    grasp_syntax::par_map(files, |(path, source)| parse_with(path, source, want))
}

/// One file's IR. A file that does not parse gives an IR with only `error` set.
pub fn parse(path: &str, source: &[u8]) -> Ir {
    parse_with(path, source, Want::ALL)
}

/// One file's IR, extracting only the optional semantic facts in `want`.
pub fn parse_with(path: &str, source: &[u8], want: Want) -> Ir {
    match read(path, source, want) {
        Ok(ir) => ir,
        Err(e) => Ir {
            path: path.into(),
            module: module_name(path),
            error: Some(e),
            lang: "python",
            ..Default::default()
        },
    }
}

fn read(path: &str, source: &[u8], want: Want) -> Result<Ir, String> {
    if source.contains(&0) {
        return Err("SyntaxError: source code cannot contain null bytes".into());
    }
    // Lines are counted in the file as it is, everything else in its text as UTF-8.
    let original = source;
    let decoded = codecs::decode(source)?;
    let source: &[u8] = &decoded;
    // A lone \r ends a line for Python, not for tree-sitter. \n is as long, so offsets hold.
    let lines: Cow<[u8]> = match source.windows(2).any(|w| w[0] == b'\r' && w[1] != b'\n')
        || source.ends_with(b"\r")
    {
        true => Cow::Owned(lone_cr(source)),
        false => Cow::Borrowed(source),
    };
    let t = tree(&lines)?;
    if !want.needs_ast() {
        let newlines = original.iter().filter(|&&c| c == b'\n').count();
        let mut ir = Ir {
            path: path.into(),
            module: module_name(path),
            lines: (newlines + usize::from(!original.is_empty() && !original.ends_with(b"\n")))
                as u32,
            lang: "python",
            ..Default::default()
        };
        semantics::populate(&mut ir, t.root_node(), &lines, want);
        return Ok(ir);
    }
    check::source(&t, &lines)?;
    let body = Lower::new(&lines, 0).block(t.root_node())?;
    if check::depth(&body) > check::MAX_DEPTH {
        return Err(format!(
            "RecursionError: nested deeper than {}",
            check::MAX_DEPTH
        ));
    }
    let mut spans = vec![];
    if want.has(Want::BODIES) && source.contains(&b'#') {
        comments(t.root_node(), &mut spans);
    }
    let text = text::Text {
        source,
        comments: spans,
    };
    let mut ir = extract::Parser::run(path, &body, &text, &snippet, want);
    semantics::populate(&mut ir, t.root_node(), &lines, want);
    ir.trim(want);
    let newlines = original.iter().filter(|&&c| c == b'\n').count();
    ir.lines = (newlines + usize::from(!original.is_empty() && !original.ends_with(b"\n"))) as u32;
    Ok(ir)
}

/// The lines of the function or class whose `def` or `class` is on `line`, decorators
/// included: (first, last), as `ast` numbers them.
pub fn definition(source: &[u8], line: usize) -> Option<(usize, usize)> {
    let t = tree(&codecs::decode(source).ok()?).ok()?;
    let mut c = t.root_node().walk();
    let mut todo = vec![t.root_node()];
    while let Some(n) = todo.pop() {
        if matches!(n.kind(), "function_definition" | "class_definition")
            && n.start_position().row + 1 == line
        {
            let start = match n.parent() {
                Some(p) if p.kind() == "decorated_definition" => p.start_position().row + 1,
                _ => line,
            };
            let body = n.child_by_field_name("body").unwrap_or(n);
            // The last statement, not a comment after it.
            let mut bc = body.walk();
            let last = body
                .named_children(&mut bc)
                .filter(|k| k.kind() != "comment")
                .last()
                .unwrap_or(body);
            return Some((start.min(line), last.end_position().row + 1));
        }
        if n.start_position().row < line {
            let kids: Vec<Node> = n.children(&mut c).collect();
            todo.extend(kids.into_iter().rev());
        }
    }
    None
}
