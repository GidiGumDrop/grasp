//! One Python file's syntax tree, lowered into the IR.

pub mod conv;
mod defs;
mod expr;
pub mod roots;
mod test_facts;
mod walk;

use crate::source::{Source, last_name};
use crate::tree::{Node, Tree};
use grasp_ir as ir;
use grasp_ir::{ArgKey, Names, Numbered, Scope, ScopeKind, Sym, VarKind};
use ruff_python_ast::{Expr, FStringPartRef, Stmt};
use ruff_text_size::{Ranged, TextRange};
use std::rc::Rc;

type Ex = ir::Expr<Sym>;
type Binding = ir::Binding<Sym>;

pub fn is_test_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.starts_with("test_") || name.ends_with("_test.py")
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

pub struct Parser<'a> {
    module: Sym,
    is_pkg: bool,
    /// What the expressions being read are in: the file, or a string annotation in it.
    src: Rc<Source<'a>>,
    comments: Vec<TextRange>,
    ir: ir::Ir<Sym>,
    names: Names,
    at: State,
    want: ir::Want,
}

/// Where in the file the walk is.
#[derive(Clone, Copy)]
struct State {
    owner: Sym,
    scope: Sym,
    ctx: &'static str,
    param: Option<Sym>,
    handler: bool,
}

impl<'a> Parser<'a> {
    /// Reads the tree into the empty `file`.
    pub fn run(file: Numbered, tree: &Tree, src: Rc<Source<'a>>, want: ir::Want) -> Numbered {
        let Numbered { ir, names } = file;
        let module = ir.module;
        let comments = match want.has(ir::Want::BODIES) {
            true => tree.comments(),
            false => vec![],
        };
        let mut p = Parser {
            is_pkg: ir.path.ends_with("__init__.py"),
            module,
            src,
            comments,
            ir,
            names,
            at: State {
                owner: module,
                scope: module,
                ctx: "body",
                param: None,
                handler: false,
            },
            want,
        };
        p.ir.new_scope(module, ScopeKind::Module, None);
        p.body(tree.body());
        let (ir, names) = (p.ir, p.names);
        Numbered { ir, names }
    }

    /// The symbol of the thing `name` where the walk is.
    fn here(&mut self, name: &str) -> Sym {
        self.names.join(self.at.scope, '.', name)
    }

    fn bind(&mut self, name: &str, b: Binding, scope: Sym) {
        if self.want.has(ir::Want::LINK) {
            let name = self.names.get(name);
            self.ir.bind(scope, name, b);
        }
    }

    /// A variable's binding, read where the walk is.
    fn var(&self, kind: VarKind, sym: Sym, value: Option<Ex>, ann: Option<Ex>) -> Binding {
        Binding::Var {
            kind,
            sym,
            value: value.unwrap_or(Ex::Unknown),
            ann,
            scope: self.at.scope,
        }
    }

    fn bind_target(
        &mut self,
        t: &Expr,
        value: Option<Ex>,
        ann: Option<Ex>,
        kind: VarKind,
    ) -> Option<Sym> {
        match t {
            Expr::Name(x) => {
                let sym = self.here(&x.id);
                let b = self.var(kind, sym, value, ann);
                self.bind(&x.id, b, self.at.scope);
                Some(sym)
            }
            Expr::Tuple(_) | Expr::List(_) | Expr::Starred(_) => {
                Node::Expr(t).children(&mut |c| {
                    if let Node::Expr(e) = c {
                        self.bind_target(e, None, None, VarKind::Var);
                    }
                });
                None
            }
            Expr::Attribute(a) if matches!(&*a.value, Expr::Name(s) if s.id == "self") => {
                if let Some(cls) = self.enclosing_class() {
                    let sym = self.names.join(cls, '.', &a.attr);
                    let b = self.var(kind, sym, value, ann);
                    self.bind(&a.attr, b, cls);
                }
                None
            }
            _ => None,
        }
    }

    fn scope(&self, name: Sym) -> &Scope<Sym> {
        self.ir
            .scopes
            .get(name)
            .expect("scopes are made before use")
    }

    fn enclosing_class(&self) -> Option<Sym> {
        let mut name = self.at.scope;
        while self.scope(name).kind != ScopeKind::Class {
            name = self.scope(name).parent?;
        }
        Some(name)
    }

    fn scope_kind(&self) -> ScopeKind {
        self.scope(self.at.scope).kind
    }

    fn bind_unknown(&mut self, name: &str) {
        let sym = self.here(name);
        let b = self.var(VarKind::Var, sym, None, None);
        self.bind(name, b, self.at.scope);
    }

    fn def(&mut self, sym: Sym, kind: &'static str, s: &Stmt) {
        self.ir.defs.push(ir::Def {
            sym,
            kind,
            line: self.src.line(self.src.defined(s)),
            scope: self.at.scope,
        });
    }

    fn record_import(&mut self, target: Sym, line: u32, local: &str, source: Sym) {
        let local = self.names.get(local);
        self.ir.imports.push(ir::Import {
            target,
            line,
            nested: self.scope_kind() == ScopeKind::Function,
            local,
            source,
            module: None,
        });
        if self.want.has(ir::Want::NAMES) {
            self.ir.mentioned.insert(self.names.cut(target, '.').1);
            self.ir.names.insert(local);
        }
    }

    fn within_expr(&mut self, e: &Expr, owner: Sym, ctx: &'static str, param: Option<Sym>) {
        let old = self.at;
        (self.at.owner, self.at.ctx) = (owner, ctx);
        if ctx == "param" {
            self.at.param = param;
        }
        self.expr(e);
        self.at = old;
    }

    /// An annotation or default: what it quotes, when it is a string that quotes an expression.
    fn annotation(&mut self, e: &Expr, owner: Sym, ctx: &'static str, param: Option<Sym>) {
        let quoted = match e {
            Expr::StringLiteral(s) => conv::quoted(self.src.string(s)),
            _ => None,
        };
        let Some((inner, tree)) = &quoted else {
            return self.within_expr(e, owner, ctx, param);
        };
        let Some(e) = conv::expression(tree) else {
            return;
        };
        let outer = std::mem::replace(&mut self.src, inner.clone());
        self.within_expr(e, owner, ctx, param);
        self.src = outer;
    }

    fn conv(&mut self, e: &Expr, ann: bool) -> Ex {
        conv::conv(&self.src, &mut self.names, e, ann)
    }
}
