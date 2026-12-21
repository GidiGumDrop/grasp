//! One file's tree read into the IR. Items first: what each module declares, so paths can be
//! resolved from the file alone. Then everything, in source order.

use crate::prelude::{ATTRIBUTES, MACROS, prelude};
use grasp_ir::{
    ArgKey, Binding, Body, Call, Compare, Def, Expr, Func, Import, Ir, Param, PyStr, Raise, Ref,
    ScopeKind, Test, VarKind,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use tree_sitter::Node;

mod body;
mod exprs;
mod functions;
use functions::FnSpec;
mod items;
mod types;

fn named(n: Node) -> Vec<Node> {
    let mut c = n.walk();
    n.named_children(&mut c)
        .filter(|k| !matches!(k.kind(), "line_comment" | "block_comment"))
        .collect()
}

fn parent_of(m: &str) -> &str {
    m.rsplit_once('.').map_or("", |(p, _)| p)
}

const COMPARE: [&str; 6] = ["==", "!=", "<", ">", "<=", ">="];

pub(crate) struct Walk {
    src: Vec<u8>,
    /// Where `src` starts in the file, in bytes and lines: not 0 inside a macro's arguments.
    base: isize,
    row: usize,
    root: String,
    ir: Ir,
    module: String,
    scope: String,
    owner: String,
    ctx: &'static str,
    param: Option<String>,
    /// What `Self` stands for, inside an `impl` or a trait.
    self_ty: Option<Expr>,
    sites: HashMap<(isize, isize), u32>,
    in_tests: bool,
    /// Assertions in the function being read: (strong, weak).
    asserts: (u32, u32),
    /// Module -> each name it declares at its top -> the symbol or path it stands for.
    declared: BTreeMap<String, BTreeMap<String, String>>,
    /// Module -> names it uses that may be implicit imports -> whether one began a path.
    used: BTreeMap<String, BTreeMap<String, bool>>,
}

impl Walk {
    pub fn run(path: &str, module: &str, root: &str, src: &[u8], tree: Node) -> Ir {
        let mut w = Walk {
            src: src.to_vec(),
            base: 0,
            row: 0,
            root: root.into(),
            ir: Ir {
                path: path.into(),
                module: module.into(),
                lang: "rust",
                ..Default::default()
            },
            module: module.into(),
            scope: module.into(),
            owner: module.into(),
            ctx: "body",
            param: None,
            self_ty: None,
            sites: HashMap::new(),
            in_tests: path.split('/').any(|d| d == "tests") || path.ends_with("/tests.rs"),
            asserts: (0, 0),
            declared: BTreeMap::new(),
            used: BTreeMap::new(),
        };
        w.new_scope(module, ScopeKind::Module, None);
        w.items(tree);
        w.finish();
        w.ir
    }

    // -- small things -------------------------------------------------------------

    fn text(&self, n: Node) -> &str {
        n.utf8_text(&self.src).unwrap_or("")
    }

    fn field(&self, n: Node, f: &str) -> Option<String> {
        n.child_by_field_name(f).map(|c| self.text(c).to_string())
    }

    fn line(&self, n: Node) -> u32 {
        (n.start_position().row + self.row + 1) as u32
    }

    fn site(&mut self, n: Node) -> u32 {
        let key = (
            self.base + n.start_byte() as isize,
            self.base + n.end_byte() as isize,
        );
        let next = self.sites.len() as u32 + 1;
        *self.sites.entry(key).or_insert(next)
    }

    fn new_scope(&mut self, sym: &str, kind: ScopeKind, parent: Option<&str>) {
        grasp_syntax::new_scope(&mut self.ir, sym, kind, parent);
    }

    fn bind(&mut self, scope: &str, name: &str, b: Binding) {
        if name != "_" {
            grasp_syntax::bind(&mut self.ir, scope, name, b);
        }
    }

    fn mention(&mut self, name: &str) {
        if !name.is_empty() {
            self.ir.mentioned.insert(name.into());
        }
    }

    /// A name that, unless the module declares it, is std's or a crate's.
    fn uses(&mut self, name: &str, root: bool) {
        let e = self
            .used
            .entry(self.module.clone())
            .or_default()
            .entry(name.into())
            .or_default();
        *e |= root;
    }

    fn visibility(&self, n: Node) -> &'static str {
        let v = named(n)
            .into_iter()
            .find(|c| c.kind() == "visibility_modifier");
        match v.map(|v| self.text(v).replace(' ', "")) {
            Some(t) if t == "pub" => "public",
            Some(_) => "package",
            None => "private",
        }
    }

    // -- the end --------------------------------------------------------------------

    /// What every module may name without importing it: std's prelude and macros, the
    /// built-in attributes, `crate`, `self` and `super`, and other crates at the start of a path.
    fn finish(&mut self) {
        let used = std::mem::take(&mut self.used);
        for (module, names) in used {
            let declared = self.declared.get(&module).cloned().unwrap_or_default();
            let stars: Vec<String> = match self.ir.inline.get(&module) {
                Some(s) => s.clone(),
                None => self.ir.stars.clone(),
            };
            // A star import of a module of this file brings in what that module declares.
            let starred: BTreeSet<String> = stars
                .iter()
                .filter_map(|s| self.declared.get(s))
                .flat_map(|d| d.keys().cloned())
                .collect();
            for (name, root) in names {
                if declared.contains_key(&name) || starred.contains(&name) {
                    continue;
                }
                if self
                    .ir
                    .scopes
                    .get(&module)
                    .is_some_and(|s| s.names.contains_key(&name))
                {
                    continue;
                }
                let target = match name.as_str() {
                    "crate::" => Some(self.root.clone()),
                    "self::" => Some(module.clone()),
                    "super::" => Some(parent_of(&module).to_string()),
                    _ => {
                        if let Some(m) = name.strip_suffix('!') {
                            MACROS.binary_search(&m).is_ok().then(|| format!("std.{m}"))
                        } else if let Some(a) = name.strip_prefix('#') {
                            Some(a.to_string())
                        } else if let Some(p) = prelude(&name) {
                            Some(p.to_string())
                        } else if root && name.chars().next().is_some_and(|c| c.is_lowercase()) {
                            Some(name.clone())
                        } else {
                            None
                        }
                    }
                };
                if let Some(t) = target {
                    self.bind(&module, &name, Binding::Import(t));
                }
            }
        }
    }
}
