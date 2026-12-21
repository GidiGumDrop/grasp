//! Lowers one Python file's syntax tree into the IR.
//! to IR. Keep the two in step; the parity check compares them on real code.

mod conv;
mod defs;
mod expr;
mod test_facts;
mod walk;

use crate::ast::{self, Const, E, Expr, Node, S, Stmt};
use crate::text::Text;
use grasp_ir as ir;
use grasp_ir::{ArgKey, Binding, Scope, ScopeKind, VarKind};
use std::collections::{BTreeMap, HashMap};

pub fn is_test_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.starts_with("test_") || name.ends_with("_test.py")
}

pub fn module_name(path: &str) -> String {
    let mut parts: Vec<&str> = path
        .strip_suffix(".py")
        .unwrap_or(path)
        .split('/')
        .collect();
    if parts[0] == "src" {
        parts.remove(0);
    }
    if parts.last() == Some(&"__init__") && parts.len() > 1 {
        parts.pop();
    }
    parts.join(".")
}

/// `[A-Za-z_]\w*(\.[A-Za-z_]\w*)*`, with Python's Unicode `\w`.
fn ident(s: &str) -> bool {
    s.split('.').all(|part| {
        let mut cs = part.chars();
        cs.next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && cs.all(|c| c.is_alphanumeric() || c == '_')
    })
}

fn last(s: &str) -> &str {
    s.rsplit('.').next().unwrap_or(s)
}

pub struct Parser<'a> {
    path: &'a str,
    module: String,
    is_pkg: bool,
    text: &'a Text<'a>,
    /// Call sites by position: rank by (start, end) among the file's calls.
    sites: HashMap<(usize, usize), u32>,
    pub ir: ir::Ir,
    owner: String,
    scope: String,
    ctx: &'static str,
    param: Option<String>,
    handler: bool,
    want: ir::Want,
    /// Parses a string annotation as an expression; positions are the string's own.
    snippet: &'a dyn Fn(&str) -> Option<Expr>,
}

#[derive(Clone)]
struct State {
    owner: String,
    scope: String,
    ctx: &'static str,
    param: Option<String>,
    handler: bool,
}

impl<'a> Parser<'a> {
    pub fn run(
        path: &'a str,
        tree: &[Stmt],
        text: &'a Text<'a>,
        snippet: &'a dyn Fn(&str) -> Option<Expr>,
        want: ir::Want,
    ) -> ir::Ir {
        let module = module_name(path);
        let sites = if want.has(ir::Want::CALLS) || want.has(ir::Want::LINK) {
            let mut calls: Vec<(u32, u32, u32, u32, usize, usize)> = vec![];
            for s in tree {
                for n in Node::Stmt(s).walk() {
                    if let Node::Expr(Expr {
                        kind: E::Call(..),
                        pos,
                    }) = n
                    {
                        calls.push((
                            pos.line,
                            pos.col,
                            pos.end_line,
                            pos.end_col,
                            pos.start,
                            pos.end,
                        ));
                    }
                }
            }
            calls.sort();
            calls
                .iter()
                .enumerate()
                .map(|(i, c)| ((c.4, c.5), i as u32 + 1))
                .collect()
        } else {
            HashMap::new()
        };
        let mut scopes = BTreeMap::new();
        scopes.insert(
            module.clone(),
            Scope {
                kind: ScopeKind::Module,
                parent: None,
                names: BTreeMap::new(),
            },
        );
        let mut p = Parser {
            path,
            module: module.clone(),
            is_pkg: path.ends_with("__init__.py"),
            text,
            sites,
            ir: ir::Ir {
                path: path.into(),
                module: module.clone(),
                scopes,
                lang: "python",
                ..Default::default()
            },
            owner: module.clone(),
            scope: module,
            ctx: "body",
            param: None,
            handler: false,
            want,
            snippet,
        };
        p.body(tree);
        p.ir
    }

    fn save(&self) -> State {
        State {
            owner: self.owner.clone(),
            scope: self.scope.clone(),
            ctx: self.ctx,
            param: self.param.clone(),
            handler: self.handler,
        }
    }

    fn restore(&mut self, s: State) {
        (self.owner, self.scope, self.ctx, self.param, self.handler) =
            (s.owner, s.scope, s.ctx, s.param, s.handler);
    }

    fn site(&self, e: &Expr) -> u32 {
        // Calls in string annotations are parsed apart and are not in the tree: site 0.
        self.sites
            .get(&(e.pos.start, e.pos.end))
            .copied()
            .unwrap_or(0)
    }

    fn bind(&mut self, name: &str, b: Binding, scope: Option<&str>) {
        if !self.want.has(ir::Want::LINK) {
            return;
        }
        let s = scope.unwrap_or(&self.scope).to_string();
        let scope = self
            .ir
            .scopes
            .get_mut(&s)
            .expect("scopes are made before use");
        scope.names.entry(name.to_string()).or_default().push(b);
    }

    fn bind_target(
        &mut self,
        t: &Expr,
        value: Option<ir::Expr>,
        ann: Option<ir::Expr>,
        kind: VarKind,
    ) -> Option<String> {
        match &t.kind {
            E::Name(id) => {
                let sym = format!("{}.{id}", self.scope);
                let b = Binding::Var {
                    kind,
                    sym: sym.clone(),
                    value: value.unwrap_or(ir::Expr::Unknown),
                    ann,
                    scope: self.scope.clone(),
                };
                self.bind(id, b, None);
                Some(sym)
            }
            E::Tuple(xs) | E::List(xs) => {
                for e in xs {
                    self.bind_target(e, None, None, VarKind::Var);
                }
                None
            }
            E::Starred(v) => {
                self.bind_target(v, None, None, VarKind::Var);
                None
            }
            E::Attribute(v, attr) if matches!(&v.kind, E::Name(s) if s == "self") => {
                if let Some(cls) = self.enclosing_class() {
                    let b = Binding::Var {
                        kind,
                        sym: format!("{cls}.{attr}"),
                        value: value.unwrap_or(ir::Expr::Unknown),
                        ann,
                        scope: self.scope.clone(),
                    };
                    self.bind(attr, b, Some(&cls));
                }
                None
            }
            _ => None,
        }
    }

    fn enclosing_class(&self) -> Option<String> {
        let mut s = Some(self.scope.clone());
        while let Some(name) = s {
            let scope = &self.ir.scopes[&name];
            if scope.kind == ScopeKind::Class {
                return Some(name);
            }
            s = scope.parent.clone();
        }
        None
    }

    fn scope_kind(&self) -> ScopeKind {
        self.ir.scopes[&self.scope].kind
    }

    fn new_scope(&mut self, sym: &str, kind: ScopeKind, parent: &str) {
        self.ir
            .scopes
            .entry(sym.to_string())
            .or_insert_with(|| Scope {
                kind,
                parent: Some(parent.to_string()),
                names: BTreeMap::new(),
            });
    }

    fn bind_unknown(&mut self, name: &str) {
        let b = Binding::Var {
            kind: VarKind::Var,
            sym: format!("{}.{name}", self.scope),
            value: ir::Expr::Unknown,
            ann: None,
            scope: self.scope.clone(),
        };
        self.bind(name, b, None);
    }

    fn def(&mut self, sym: &str, kind: &'static str, line: u32) {
        let d = ir::Def {
            sym: sym.into(),
            kind,
            line,
            scope: self.scope.clone(),
        };
        self.ir.defs.push(d);
    }

    fn record_import(&mut self, target: &str, line: u32, local: &str, source: &str) {
        let nested = self.scope_kind() == ScopeKind::Function;
        self.ir.imports.push(ir::Import {
            target: target.into(),
            line,
            nested,
            local: local.into(),
            source: source.into(),
            module: None,
        });
        if self.want.has(ir::Want::NAMES) {
            self.ir.mentioned.insert(last(target).to_string());
            self.ir.names.insert(local.to_string());
        }
    }

    fn within_expr(&mut self, e: &Expr, owner: &str, ctx: &'static str, param: Option<String>) {
        let old = self.save();
        (self.owner, self.ctx) = (owner.to_string(), ctx);
        if ctx == "param" {
            self.param = param;
        }
        self.expr(e);
        self.restore(old);
    }

    fn unquote(&self, e: &Expr) -> Expr {
        if let E::Constant(Const::Str(v)) = &e.kind
            && let Some(parsed) = v.as_str().and_then(self.snippet)
        {
            return parsed;
        }
        e.clone()
    }
}
