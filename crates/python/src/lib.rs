//! Python source to grasp IR, read with ruff's parser.
//!
//! Known difference from CPython, rare in real code: a source encoding that is neither UTF-8 nor
//! a single-byte codec (`coding: shift_jis`, `coding: utf-16`) does not parse. See codecs.rs.

mod codecs;
mod extract;
mod semantics;
mod source;
mod strings;
mod tree;

pub use extract::is_test_file;
pub use extract::roots::{Roots, is_project_file};
use grasp_ir::{Ir, Numbered, Want};
use ruff_python_ast::Stmt;
use ruff_text_size::Ranged;
use source::Source;
use std::borrow::Cow;
use std::rc::Rc;
use tree::{Node, Tree};

/// The text with every `\r` that ends a line by itself made `\n`, which is as long.
fn newlines(text: Cow<str>) -> Cow<str> {
    if memchr::memchr(b'\r', text.as_bytes()).is_none() {
        return text;
    }
    let mut chars = text.chars().peekable();
    let mut out = String::with_capacity(text.len());
    while let Some(c) = chars.next() {
        let alone = c == '\r' && chars.peek() != Some(&'\n');
        out.push(if alone { '\n' } else { c });
    }
    Cow::Owned(out)
}

/// Many files' IRs, in their order, parsed on every core.
pub fn parse_many(files: &[(String, Vec<u8>)]) -> Vec<Ir> {
    grasp_syntax::par_map(files, |(path, source)| parse(path, source))
}

/// Many files' IRs, given their paths, modules and contents, extracting only the optional
/// semantic facts in `want`.
pub fn parse_many_with(files: &[(String, String, Vec<u8>)], want: Want) -> Vec<Ir> {
    grasp_syntax::par_map(files, |(path, module, source)| {
        read(path, module, source, want).text()
    })
}

/// One file's IR. A file that does not parse gives an IR with only `error` set.
pub fn parse(path: &str, source: &[u8]) -> Ir {
    let module = Roots::default().module_name(path);
    read(path, &module, source, Want::ALL).text()
}

/// The IR of the file at `path`, which is `module`, with its names in a table, extracting only
/// the optional semantic facts in `want`.
pub fn read(path: &str, module: &str, source: &[u8], want: Want) -> Numbered {
    let empty = |error| Numbered::empty(path, module, "python", error);
    extract(empty(None), source, want).unwrap_or_else(|e| empty(Some(e)))
}

fn extract(mut file: Numbered, source: &[u8], want: Want) -> Result<Numbered, String> {
    if memchr::memchr(0, source).is_some() {
        return Err("SyntaxError: source code cannot contain null bytes".into());
    }
    let text = newlines(codecs::decode(source)?);
    let mut tree = Tree::parse(&text)?;
    let src = Rc::new(Source::new(text, std::mem::take(&mut tree.calls)));
    if want.needs_ast() {
        file = extract::Parser::run(file, &tree, src.clone(), want);
    }
    semantics::populate(&mut file, tree.body(), &src, want);
    if want.has(Want::NAMES) {
        file.name_params();
    }
    file.ir.trim(want);
    // Lines are counted in the file as it is.
    let newlines = memchr::memchr_iter(b'\n', source).count();
    let unfinished = !source.is_empty() && !source.ends_with(b"\n");
    file.ir.lines = (newlines + usize::from(unfinished)) as u32;
    file.ir.shebang = grasp_ir::shebang(source);
    Ok(file)
}

/// The lines of the function or class whose `def` or `class` is on `line`, decorators
/// included: (first, last), as `ast` numbers them.
pub fn definition(source: &[u8], line: usize) -> Option<(usize, usize)> {
    let text = newlines(codecs::decode(source).ok()?);
    let tree = Tree::parse(&text).ok()?;
    let src = Source::new(Cow::Borrowed(&text), vec![]);
    let mut found = None;
    for s in tree.body() {
        Node::Stmt(s).walk(|n| {
            if let Node::Stmt(s @ (Stmt::FunctionDef(_) | Stmt::ClassDef(_))) = n
                && src.line(src.defined(s)) as usize == line
            {
                found = Some((src.line(s.start()) as usize, src.line(s.end()) as usize));
            }
        });
    }
    found
}
