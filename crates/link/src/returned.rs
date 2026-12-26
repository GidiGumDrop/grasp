//! What calls give, and what `with` binds.

use crate::memo::{Kind, Types};
use crate::{EMPTY, Expr, Id, Linker};

const YIELDS: [&str; 10] = [
    "AsyncGenerator",
    "Generator",
    "AsyncIterator",
    "Iterator",
    "AsyncIterable",
    "Iterable",
    "AbstractAsyncContextManager",
    "AbstractContextManager",
    "AsyncContextManager",
    "ContextManager",
];

fn last(s: &str) -> &str {
    s.rsplit('.').next().unwrap_or(s)
}

impl Linker {
    /// The type bound by `with x as name`.
    pub(crate) fn entered(&mut self, x: &Expr, scope: Id) -> Types {
        if let Expr::Call(f, ..) = x {
            let callee = self.ev(f, scope).sym;
            if let Some(fd) = self.func(callee)
                && let Some(Expr::Sub(inner, index)) = &fd.ret
            {
                let fscope = fd.scope;
                let base = self.ev(inner, fscope).sym.unwrap_or(EMPTY);
                if YIELDS.contains(&last(self.name(base))) {
                    let first = match &**index {
                        Expr::List(xs) => xs.first(),
                        other => Some(other),
                    };
                    return self.ann(first, fscope, 0);
                }
            }
        }
        self.ev(x, scope).types
    }

    /// The type of the `i`-th of what a call of `func` gives together.
    pub(crate) fn returned_nth(&mut self, func: &Expr, i: i128, scope: Id) -> Types {
        let sym = self.ev(func, scope).sym;
        let Some(f) = self.func(sym) else {
            return Types::None;
        };
        let one = match &f.ret {
            Some(Expr::List(all)) => usize::try_from(i).ok().and_then(|i| all.get(i)),
            _ => None,
        };
        self.ann(one, f.scope, 0)
    }

    pub(crate) fn returned(&mut self, func: &Expr, scope: Id) -> Types {
        // The receiver is evaluated once: twice would double the work for each call in a chain.
        let (recv, r) = match func {
            Expr::Attr(recv, name) => {
                let recv = self.ev(recv, scope);
                let r = self.attr(&recv, *name);
                (Some(recv.types), r)
            }
            _ => (None, self.ev(func, scope)),
        };
        if let Some(fd) = self.func(r.sym) {
            let Some(ret) = &fd.ret else {
                return Types::None;
            };
            let is_self = matches!(ret, Expr::Name(n) if matches!(self.name(*n), "Self" | "Self "));
            if let (true, Some(t)) = (is_self, recv) {
                let of = |(k, _): &&(Kind, Id)| matches!(k, Kind::Inst | Kind::Cls);
                return self.types(t.iter().filter(of).map(|&(_, t)| (Kind::Inst, t)).collect());
            }
            let fscope = fd.scope;
            return self.ann(Some(ret), fscope, 0);
        }
        let mut out = vec![];
        let call = self.sym("__call__");
        for &(kind, t) in r.types.iter() {
            let upper = last(self.name(t))
                .chars()
                .next()
                .is_some_and(char::is_uppercase);
            if kind == Kind::Cls || (kind == Kind::Ext && upper) {
                out.push((Kind::Inst, t));
            } else if kind == Kind::Inst {
                let c = self.class_attr(t, call).sym;
                if let Some(g) = self.func(c)
                    && g.ret.is_some()
                {
                    let gscope = g.scope;
                    out.extend(self.ann(g.ret.as_ref(), gscope, 0).iter().copied());
                }
            }
        }
        self.types(out)
    }
}
