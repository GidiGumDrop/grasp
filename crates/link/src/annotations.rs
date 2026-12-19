//! What an annotation denotes: the types it names, through aliases, unions and generics.

use crate::memo::{Kind, Types};
use crate::resolve::none;
use crate::{EMPTY, Id, Linker};
use grasp_ir::{Binding, Expr, VarKind};

/// Wrappers an annotation sees through: `Optional[T]` is T.
const TRANSPARENT: [&str; 6] = [
    "typing.Annotated",
    "typing.Optional",
    "typing.ClassVar",
    "typing.Final",
    "typing_extensions.Annotated",
    "sqlalchemy.orm.Mapped",
];
const MAX_ANN_DEPTH: u32 = 8;

impl Linker {
    /// Types an annotation denotes, seen as instances.
    pub(crate) fn ann(&mut self, x: Option<&Expr>, scope: Id, depth: u32) -> Types {
        let Some(x) = x.filter(|_| depth <= MAX_ANN_DEPTH) else {
            return none();
        };
        match x {
            Expr::Union(xs) => {
                let all: Vec<Types> = xs
                    .iter()
                    .map(|i| self.ann(Some(i), scope, depth + 1))
                    .collect();
                self.union(all)
            }
            Expr::Sub(inner, index) => {
                let base = self.ev(inner, scope).sym.map(|b| self.name(b));
                let first = match &**index {
                    Expr::List(xs) if !xs.is_empty() => &xs[0],
                    other => other,
                };
                let base = base.as_deref().unwrap_or("");
                if TRANSPARENT.contains(&base) {
                    return self.ann(Some(first), scope, depth + 1);
                }
                if base == "builtins.type" {
                    let t = self.ann(Some(first), scope, depth + 1);
                    return self.types(t.iter().map(|&(_, t)| (Kind::Cls, t)).collect());
                }
                self.ann(Some(inner), scope, depth + 1)
            }
            Expr::Name(_) | Expr::Attr(..) => {
                let r = self.ev(x, scope);
                let out: Vec<_> = r
                    .types
                    .iter()
                    .filter(|&&(k, t)| {
                        k == Kind::Cls
                            || (k == Kind::Ext && &**self.strings.name(t) != "typing.Self")
                    })
                    .map(|&(_, t)| (Kind::Inst, t))
                    .collect();
                if !out.is_empty() {
                    return self.types(out);
                }
                self.alias(r.sym, depth + 1).unwrap_or_else(none)
            }
            _ => none(),
        }
    }

    /// The types of `sym` when it is a type alias: a variable assigned a type expression.
    fn alias(&mut self, sym: Option<Id>, depth: u32) -> Option<Types> {
        let text = self.name(sym.filter(|&s| s != EMPTY)?);
        let (scope, name) = text.rsplit_once('.')?;
        let (scope, name) = (self.sym(scope), self.sym(name));
        for b in self.bound(scope, name)?.iter() {
            if let Binding::Var {
                kind: VarKind::Var,
                value,
                scope: vs,
                ..
            } = b
                && matches!(
                    value,
                    Expr::Name(_) | Expr::Attr(..) | Expr::Sub(..) | Expr::Union(_)
                )
            {
                let vs = self.sym(vs);
                return Some(self.ann(Some(value), vs, depth));
            }
        }
        None
    }
}
