//! One file's tree read into the IR. Items first: what each module declares, so paths can be
//! resolved from the file alone. Then everything, in source order.

use crate::parse::{Kind, Node, inline_names};
use crate::prelude::{ATTRIBUTES, MACROS, prelude};
use grasp_ir::{
    ArgKey, Body, Call, Compare, Def, Func, Import, Ir, Named, Names, Numbered, Param, PyStr,
    Raise, Ref, ScopeKind, Sym, Test, VarKind, Want,
};
use grasp_syntax::Nested;
use grasp_syntax::tree::{Field, Sites};
use rustc_hash::FxHashMap;
use sha2::{Digest, Sha256};
use std::borrow::Cow;

mod body;
pub(crate) mod exprs;
pub(crate) mod functions;
use functions::FnSpec;
mod items;
mod types;

type Expr = grasp_ir::Expr<Sym>;
type Binding = grasp_ir::Binding<Sym>;

/// A path's text without whitespace.
fn compact(path: &str) -> Cow<'_, str> {
    match path.contains(char::is_whitespace) {
        true => path.replace(char::is_whitespace, "").into(),
        false => path.into(),
    }
}

/// Puts the children of `n` on a stack, the first on top.
fn push_children<'t>(todo: &mut Vec<Node<'t>>, n: Node<'t>) {
    let from = todo.len();
    todo.extend(n.children());
    todo[from..].reverse();
}

/// What the walk found out about the nodes of the tree.
pub(crate) struct Found {
    /// The number of each call.
    pub sites: Sites,
    /// Where a function or a type begins -> its symbol, for an `impl` that of its type.
    pub symbols: FxHashMap<u32, Sym>,
}

pub(crate) struct Walk {
    root: Sym,
    ir: Ir<Sym>,
    names: Names,
    want: Want,
    module: Sym,
    scope: Sym,
    owner: Sym,
    ctx: &'static str,
    /// What `Self` stands for, inside an `impl` or a trait.
    self_ty: Option<Expr>,
    sites: Sites,
    nested: Nested,
    symbols: FxHashMap<u32, Sym>,
    in_tests: bool,
    /// Assertions in the function being read: (strong, weak).
    asserts: (u32, u32),
    /// Module -> each name it declares at its top -> the symbol or path it stands for.
    declared: Named<Named<Sym>>,
    /// Module -> names it uses that may be implicit imports -> whether one began a path.
    used: Named<Named<bool>>,
}

impl Walk {
    /// Reads the tree into the empty `file`, and gives what it found out about the nodes.
    pub fn run(file: Numbered, root: &str, want: Want, tree: Node) -> (Numbered, Found) {
        let Numbered { ir, mut names } = file;
        let module = ir.module;
        let in_tests = ir.path.split('/').any(|d| d == "tests") || ir.path.ends_with("/tests.rs");
        let mut w = Walk {
            root: names.get(root),
            in_tests,
            ir,
            names,
            want,
            module,
            scope: module,
            owner: module,
            ctx: "body",
            self_ty: None,
            sites: Sites::default(),
            nested: Default::default(),
            symbols: FxHashMap::default(),
            asserts: (0, 0),
            declared: Named::default(),
            used: Named::default(),
        };
        w.ir.new_scope(module, ScopeKind::Module, None);
        w.items(tree);
        w.finish();
        let (ir, names) = (w.ir, w.names);
        let found = Found {
            sites: w.sites,
            symbols: w.symbols,
        };
        (Numbered { ir, names }, found)
    }

    // -- small things -------------------------------------------------------------

    /// The number of the child of `n` that is its `f`.
    fn field(&mut self, n: Node, f: Field) -> Option<Sym> {
        n.get(f).map(|c| self.names.get(c.text()))
    }

    fn name_of(&mut self, n: Node) -> Sym {
        let name = n.get(Field::Name).map_or("", Node::text);
        self.names.get(name)
    }

    /// The symbol of the thing `name` in a module, type or function.
    fn within(&mut self, outer: Sym, name: Sym) -> Sym {
        self.names.joined(outer, '.', name)
    }

    /// A macro's name, as calls of it are named.
    fn bang(&mut self, name: &str) -> Sym {
        let name = self.names.get(name);
        self.names.join(name, '!', "")
    }

    fn bind(&mut self, scope: Sym, name: Sym, b: Binding) {
        if &self.names[name] != "_" {
            self.ir.bind(scope, name, b);
        }
    }

    fn mention(&mut self, name: Sym) {
        if self.want.has(Want::NAMES) && !self.names[name].is_empty() {
            self.ir.mentioned.insert(name);
        }
    }

    /// A name that, unless the module declares it, is std's or a crate's.
    fn uses(&mut self, name: Sym, root: bool) {
        let used = self.used.or_insert_with(self.module, Named::default);
        *used.or_insert_with(name, || false) |= root;
    }

    fn visibility(&self, n: Node) -> &'static str {
        let v = n.children().find(|c| c.kind() == Kind::Visibility);
        match v.map(|v| v.text().trim()) {
            Some("pub") => "public",
            Some(_) => "package",
            None => "private",
        }
    }

    // -- the end --------------------------------------------------------------------

    /// What every module may name without importing it: std's prelude and macros, the
    /// built-in attributes, `crate`, `self` and `super`, and other crates at the start of a path.
    fn finish(&mut self) {
        let used = std::mem::take(&mut self.used);
        for (module, names) in &used {
            let stars = self.ir.inline.get(*module).unwrap_or(&self.ir.stars);
            // A star import of a module of this file brings in what that module declares.
            let mut known: Vec<&Named<Sym>> = vec![];
            known.extend(self.declared.get(*module));
            known.extend(stars.iter().filter_map(|s| self.declared.get(*s)));
            let scope = self.ir.scopes.get(*module);
            let implicit = |name: Sym| {
                !known.iter().any(|k| k.has(name)) && !scope.is_some_and(|s| s.names.has(name))
            };
            let names: Vec<_> = names.iter().filter(|(n, _)| implicit(*n)).collect();
            for &&(name, root) in &names {
                if let Some(to) = self.implicit(*module, name, root) {
                    self.bind(*module, name, Binding::Import(to));
                }
            }
        }
    }

    /// What a name that `module` does not declare stands for there, `root` if it begins a path.
    fn implicit(&mut self, module: Sym, name: Sym, root: bool) -> Option<Sym> {
        let text = &self.names[name];
        match text {
            "crate::" => return Some(self.root),
            "self::" => return Some(module),
            "super::" => return Some(self.names.cut(module, '.').0),
            _ => {}
        }
        if let Some(m) = text.strip_suffix('!') {
            let m = MACROS[MACROS.binary_search(&m).ok()?];
            let std = self.names.get("std");
            return Some(self.names.join(std, '.', m));
        }
        if text.starts_with('#') {
            return Some(self.names.cut(name, '#').1);
        }
        if let Some(p) = prelude(text) {
            return Some(self.names.get(p));
        }
        (root && text.starts_with(char::is_lowercase)).then_some(name)
    }
}
