//! Rust source to grasp IR. One linker resolves each language and rules read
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
mod parse;
mod prelude;
mod semantics;
mod walk;

pub use crates::{Crate, crate_of, module_name};
use grasp_ir::{Ir, Numbered, Want};
use parse::{Kind, Node};

/// One file's IR, as module `module` of the crate whose root module is `root` (see
/// `module_name`). A file that does not parse gives an IR with only `error`.
pub fn parse(path: &str, module: &str, root: &str, source: &[u8]) -> Ir {
    parse_with(path, module, root, source, Want::ALL)
}

/// One file's IR, extracting only the optional semantic facts in `want`.
pub fn parse_with(path: &str, module: &str, root: &str, source: &[u8], want: Want) -> Ir {
    read(path, module, root, source, want).text()
}

/// The same with its names in a table.
pub fn read(path: &str, module: &str, root: &str, source: &[u8], want: Want) -> Numbered {
    let fail = |e: String| Numbered::empty(path, module, "rust", Some(e));
    let Ok(text) = std::str::from_utf8(source) else {
        return fail("SyntaxError: the file is not UTF-8".into());
    };
    let tree = match parse::parse(text) {
        Ok(t) => t,
        Err(line) => return fail(format!("SyntaxError: line {line}")),
    };
    let file = Numbered::empty(path, module, "rust", None);
    let (mut file, found) = grasp_syntax::deep(|| walk::Walk::run(file, root, want, tree.root()));
    semantics::populate(&mut file, found, tree.root(), source, want);
    if want.has(Want::NAMES) {
        grasp_syntax::mention::note(&mut file, text, tree.comments(0, u32::MAX));
    }
    file.ir.trim(want);
    file.ir.lines = tree.line_count();
    file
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
    let tree = parse::parse(std::str::from_utf8(source).ok()?).ok()?;
    let mut todo = vec![tree.root()];
    while let Some(list) = todo.pop() {
        // Where the attributes just before begin.
        let mut above = None;
        for n in list.children() {
            if n.kind() == Kind::AttributeItem {
                above.get_or_insert(n.line());
                continue;
            }
            let first = above.take().unwrap_or(n.line());
            if n.line() as usize == line && defines(n) {
                return Some((first as usize, n.end_line() as usize));
            }
            if n.line() as usize <= line && n.end_line() as usize >= line {
                todo.push(n);
            }
        }
    }
    None
}

fn defines(n: Node) -> bool {
    matches!(
        n.kind(),
        Kind::Function | Kind::Struct | Kind::Enum | Kind::Trait | Kind::Impl | Kind::Union
    )
}
