//! Rust source to grasp IR, with tree-sitter. One linker resolves each language and rules read
//! Rust through the same schema as Python, TypeScript, and Go (docs/schema.md).
//!
//! How Rust maps onto it:
//! - A module is the crate name, then the module path (`grasp_link.resolve`); crates.rs names
//!   them from Cargo.toml. A `mod x { .. }` written in a file is a module of its own.
//! - Structs, enums, unions and traits are classes. `impl` blocks add their methods to the
//!   type's scope, from whichever file. `impl Trait for T` is recorded as `implements`, and the
//!   linker looks methods up through it as through a base class.
//! - `use` is an import, `pub use` a re-export, `use x::*` a star import. Names from std's
//!   prelude, and crate names that begin a path, are bound as implicit imports.
//! - A macro is called as `name!`, its arguments read as expressions where they parse as such.
//!   Attributes are decorators, the built-in ones named plainly (`test`, `derive`).
//! - `#[test]` functions are collected tests; `assert_eq!`, `assert_ne!` and `assert!(a == b)`
//!   are strong assertions, other `assert!`s weak.
//!
//! Not seen: what macros expand to, types the linker cannot infer (closure parameters, generic
//! parameters, `?` and `.await` results), and code under `#[cfg]` is read whatever the flags.

mod crates;
mod prelude;
mod semantics;
mod walk;

pub use crates::{Crate, crate_of, module_name};
use grasp_ir::{Ir, Want};
use tree_sitter::{Node, Parser};

thread_local! {
    static PARSER: std::cell::RefCell<Option<Parser>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn tree(source: &[u8]) -> Result<tree_sitter::Tree, String> {
    PARSER.with_borrow_mut(|slot| {
        if slot.is_none() {
            let mut p = Parser::new();
            p.set_language(&tree_sitter_rust::LANGUAGE.into())
                .map_err(|e| e.to_string())?;
            *slot = Some(p);
        }
        slot.as_mut()
            .and_then(|p| p.parse(source, None))
            .ok_or_else(|| "the parser gave up".to_string())
    })
}

/// One file's IR, as module `module` of the crate whose root module is `root` (see
/// `module_name`). A file that does not parse gives an IR with only `error`.
pub fn parse(path: &str, module: &str, root: &str, source: &[u8]) -> Ir {
    parse_with(path, module, root, source, Want::ALL)
}

/// One file's IR, extracting only the optional semantic facts in `want`.
pub fn parse_with(path: &str, module: &str, root: &str, source: &[u8], want: Want) -> Ir {
    let fail = |e: String| Ir {
        path: path.into(),
        module: module.into(),
        error: Some(e),
        lang: "rust",
        ..Default::default()
    };
    if std::str::from_utf8(source).is_err() {
        return fail("SyntaxError: the file is not UTF-8".into());
    }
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
    let mut ir = grasp_syntax::deep(|| walk::Walk::run(path, module, root, source, t.root_node()));
    semantics::populate(&mut ir, t.root_node(), source, want);
    ir.trim(want);
    let newlines = source.iter().filter(|&&c| c == b'\n').count();
    ir.lines = (newlines + usize::from(!source.is_empty() && !source.ends_with(b"\n"))) as u32;
    ir
}

/// Each file's IR, in order, from (path, module, root, source), on every core.
pub fn parse_many(files: &[(String, String, String, Vec<u8>)]) -> Vec<Ir> {
    parse_many_with(files, Want::ALL)
}

/// Each file's IR, extracting only the optional semantic facts in `want`.
pub fn parse_many_with(files: &[(String, String, String, Vec<u8>)], want: Want) -> Vec<Ir> {
    grasp_syntax::par_map(files, |(p, m, r, s)| parse_with(p, m, r, s, want))
}

/// The lines of the function, struct, enum, trait or impl that starts on `line`, attributes
/// included: (first, last).
pub fn definition(source: &[u8], line: usize) -> Option<(usize, usize)> {
    let t = tree(source).ok()?;
    let mut c = t.root_node().walk();
    let mut todo = vec![t.root_node()];
    while let Some(n) = todo.pop() {
        let item = matches!(
            n.kind(),
            "function_item"
                | "struct_item"
                | "enum_item"
                | "trait_item"
                | "impl_item"
                | "union_item"
        );
        if item && n.start_position().row + 1 == line {
            let mut first = line;
            let mut p = n.prev_named_sibling();
            while let Some(a) = p.filter(|a| a.kind() == "attribute_item") {
                first = a.start_position().row + 1;
                p = a.prev_named_sibling();
            }
            return Some((first, n.end_position().row + 1));
        }
        if n.start_position().row < line {
            let kids: Vec<Node> = n.children(&mut c).collect();
            todo.extend(kids.into_iter().rev());
        }
    }
    None
}
