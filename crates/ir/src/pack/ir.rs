//! How each part of the IR is written to a pack.

use super::{Pack, Packer, Unpack, Unpacker};
use crate::*;

macro_rules! structs {
    ($($name:ident { $($f:ident),+ $(,)? })+) => {$(
        impl<N: Name> Pack for $name<N> {
            fn put<'a>(&'a self, p: &mut Packer<'a>) {
                // Naming every field makes a new one an error here, not a value lost.
                let $name { $($f),+ } = self;
                $($f.put(p);)+
            }
        }
        impl<N: Name> Unpack for $name<N> {
            fn get(u: &mut Unpacker) -> Option<Self> {
                Some($name { $($f: Unpack::get(u)?),+ })
            }
        }
    )+};
}
structs! {
    Scope { kind, parent, names }
    Param { name, ann, role, has_default }
    Func { params, scope, cls, ret, prop }
    Def { sym, kind, line, scope }
    Call { site, line, owner, ctx, param, name, func, args, scope }
    Element { site, line, owner, what, attributes, scope }
    Ref { owner, line, ctx, param, expr, scope }
    Import { target, line, nested, local, source, module }
    Test { sym, collected, strong, weak }
    Raise { owner, line, in_handler, expr, scope }
    Compare { owner, line, left, right, scope }
    Body { sym, hash, size }
    Catch { owner, line, expr, scope, how }
    Ir {
        path, module, error, lines, defs, bases, funcs, decorators, calls, refs, imports, stars,
        tests, raises, compares, access, bodies, mentioned, names, scopes, lang, inline,
        implements, visibility, generated, field_types, reexports, dynamic, discarded,
        asyncs, awaited, catches,
        propagates, skipped, flows, routes, requests, bindings, shebang, chains, redirects,
        unquoted, elements,
    }
}

impl<N: Name> Pack for Access<N> {
    fn put<'a>(&'a self, p: &mut Packer<'a>) {
        let Access { owner, line, names } = self;
        owner.put(p);
        line.put(p);
        names.iter().for_each(|s| s.put(p));
    }
}

impl<N: Name> Unpack for Access<N> {
    fn get(u: &mut Unpacker) -> Option<Self> {
        Some(Access {
            owner: Unpack::get(u)?,
            line: Unpack::get(u)?,
            names: [N::get(u)?, N::get(u)?, N::get(u)?],
        })
    }
}

impl Pack for Flow {
    fn put<'a>(&'a self, p: &mut Packer<'a>) {
        let Flow { from, to, kind } = self;
        from.put(p);
        to.put(p);
        kind.put(p);
    }
}

impl Unpack for Flow {
    fn get(u: &mut Unpacker) -> Option<Self> {
        Some(Flow {
            from: Unpack::get(u)?,
            to: Unpack::get(u)?,
            kind: Unpack::get(u)?,
        })
    }
}

macro_rules! enums {
    ($($name:ident { $($n:literal $v:ident),+ })+) => {$(
        impl Pack for $name {
            fn put<'a>(&'a self, p: &mut Packer<'a>) {
                p.out.byte(match self { $($name::$v => $n),+ });
            }
        }
        impl Unpack for $name {
            fn get(u: &mut Unpacker) -> Option<Self> {
                Some(match u.rest.byte()? { $($n => $name::$v,)+ _ => return None })
            }
        }
    )+};
}
enums! {
    VarKind { 0 Var, 1 Ctx }
    ScopeKind { 0 Module, 1 Class, 2 Function }
}

impl<N: Name> Pack for ArgKey<N> {
    fn put<'a>(&'a self, p: &mut Packer<'a>) {
        match self {
            ArgKey::Pos(i) => {
                p.out.byte(1);
                i.put(p);
            }
            ArgKey::Kw(k) => {
                p.out.byte(0);
                k.put(p);
            }
        }
    }
}

impl<N: Name> Unpack for ArgKey<N> {
    fn get(u: &mut Unpacker) -> Option<Self> {
        Some(match bool::get(u)? {
            true => ArgKey::Pos(Unpack::get(u)?),
            false => ArgKey::Kw(Unpack::get(u)?),
        })
    }
}

impl<N: Name> Pack for Binding<N> {
    fn put<'a>(&'a self, p: &mut Packer<'a>) {
        match self {
            Binding::Var {
                kind,
                sym,
                value,
                ann,
                scope,
            } => {
                p.out.byte(0);
                kind.put(p);
                sym.put(p);
                value.put(p);
                ann.put(p);
                scope.put(p);
            }
            Binding::Import(s) => {
                p.out.byte(1);
                s.put(p);
            }
            Binding::Def(s) => {
                p.out.byte(2);
                s.put(p);
            }
            Binding::Param {
                sym,
                ann,
                outer,
                role,
            } => {
                p.out.byte(3);
                sym.put(p);
                ann.put(p);
                outer.put(p);
                role.put(p);
            }
        }
    }
}

impl<N: Name> Unpack for Binding<N> {
    fn get(u: &mut Unpacker) -> Option<Self> {
        Some(match u.rest.byte()? {
            0 => Binding::Var {
                kind: Unpack::get(u)?,
                sym: Unpack::get(u)?,
                value: Unpack::get(u)?,
                ann: Unpack::get(u)?,
                scope: Unpack::get(u)?,
            },
            1 => Binding::Import(Unpack::get(u)?),
            2 => Binding::Def(Unpack::get(u)?),
            3 => Binding::Param {
                sym: Unpack::get(u)?,
                ann: Unpack::get(u)?,
                outer: Unpack::get(u)?,
                role: Unpack::get(u)?,
            },
            _ => return None,
        })
    }
}

impl Pack for PyStr {
    fn put<'a>(&'a self, p: &mut Packer<'a>) {
        match self.as_str() {
            Some(s) => {
                p.out.byte(1);
                p.text(s);
            }
            None => {
                p.out.byte(0);
                p.out.num(self.codes().count() as u64);
                self.codes().for_each(|c| p.out.num(c.into()));
            }
        }
    }
}

impl Unpack for PyStr {
    fn get(u: &mut Unpacker) -> Option<Self> {
        if bool::get(u)? {
            return u.text().map(PyStr::from);
        }
        let mut s = PyStr::new();
        for v in Vec::<u32>::get(u)? {
            s.push_code(v)?;
        }
        Some(s)
    }
}

/// Deeper than any source an extractor accepts; only damaged bytes nest further.
const DEEPEST: usize = 100_000;

thread_local! {
    static DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl<N: Name> Pack for Expr<N> {
    fn put<'a>(&'a self, p: &mut Packer<'a>) {
        stacker::maybe_grow(64 * 1024, 1024 * 1024, || put_expr(self, p));
    }
}

impl<N: Name> Unpack for Expr<N> {
    fn get(u: &mut Unpacker) -> Option<Self> {
        let depth = DEPTH.get();
        if depth > DEEPEST {
            return None;
        }
        DEPTH.set(depth + 1);
        let e = stacker::maybe_grow(64 * 1024, 1024 * 1024, || get_expr(u));
        DEPTH.set(depth);
        e
    }
}

fn put_expr<'a, N: Name>(e: &'a Expr<N>, p: &mut Packer<'a>) {
    let mut tag = |n: u8| p.out.byte(n);
    match e {
        Expr::Name(s) => {
            tag(0);
            s.put(p);
        }
        Expr::Attr(x, s) => {
            tag(1);
            x.put(p);
            s.put(p);
        }
        Expr::Call(f, site, line) => {
            tag(2);
            f.put(p);
            site.put(p);
            line.put(p);
        }
        Expr::Sub(a, b) => {
            tag(3);
            a.put(p);
            b.put(p);
        }
        Expr::Union(xs) => {
            tag(4);
            xs.put(p);
        }
        Expr::List(xs) => {
            tag(5);
            xs.put(p);
        }
        Expr::Dict(xs) => {
            tag(6);
            xs.put(p);
        }
        Expr::Str(s) => {
            tag(7);
            s.put(p);
        }
        Expr::Int(n) => {
            tag(8);
            p.out.raw(&n.to_le_bytes());
        }
        Expr::BigInt(s) => {
            tag(9);
            s.put(p);
        }
        Expr::FStr(xs) => {
            tag(10);
            xs.put(p);
        }
        Expr::None => tag(11),
        Expr::Absent => tag(12),
        Expr::Ellipsis => tag(13),
        Expr::Unknown => tag(14),
    }
}

fn get_expr<N: Name>(u: &mut Unpacker) -> Option<Expr<N>> {
    Some(match u.rest.byte()? {
        0 => Expr::Name(Unpack::get(u)?),
        1 => Expr::Attr(Unpack::get(u)?, Unpack::get(u)?),
        2 => Expr::Call(Unpack::get(u)?, Unpack::get(u)?, Unpack::get(u)?),
        3 => Expr::Sub(Unpack::get(u)?, Unpack::get(u)?),
        4 => Expr::Union(Unpack::get(u)?),
        5 => Expr::List(Unpack::get(u)?),
        6 => Expr::Dict(Unpack::get(u)?),
        7 => Expr::Str(Unpack::get(u)?),
        8 => Expr::Int(i128::from_le_bytes(u.rest.raw(16)?.try_into().ok()?)),
        9 => Expr::BigInt(Unpack::get(u)?),
        10 => Expr::FStr(Unpack::get(u)?),
        11 => Expr::None,
        12 => Expr::Absent,
        13 => Expr::Ellipsis,
        14 => Expr::Unknown,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::{pack, pack_named, unpack};

    fn every_expr() -> Expr {
        let mut lone = PyStr::from("a");
        lone.push_code(0xD800).unwrap();
        let name = |s: &str| Expr::Name(s.into());
        Expr::List(vec![
            Expr::Attr(Box::new(name("x")), "y".into()),
            Expr::Call(Box::new(name("f")), 3, 400),
            Expr::Sub(Box::new(name("x")), Box::new(Expr::Int(i128::MIN))),
            Expr::Union(vec![Expr::None, Expr::Absent]),
            Expr::Dict(vec![(None, name("k")), (Some(name("k")), Expr::Ellipsis)]),
            Expr::Str(lone),
            Expr::Str("é".into()),
            Expr::BigInt("99".into()),
            Expr::FStr(vec![Expr::Unknown]),
        ])
    }

    fn every_field() -> Ir {
        let e = every_expr();
        let s = String::from;
        Ir {
            path: s("a.py"),
            module: s("a"),
            error: Some(s("bad")),
            lines: 9,
            lang: "python",
            generated: true,
            defs: vec![Def {
                sym: s("a.f"),
                kind: "function",
                line: 1,
                scope: s("a"),
            }],
            bases: [(s("a.C"), (s("a"), vec![e.clone()]))].into(),
            compares: vec![Compare {
                owner: s("a"),
                line: 2,
                left: vec![e.clone()],
                right: vec![],
                scope: s("a"),
            }],
            access: vec![Access {
                owner: s("a"),
                line: 1,
                names: [s("x"), s("y"), s("z")],
            }],
            scopes: [(
                s("a"),
                Scope {
                    kind: ScopeKind::Module,
                    parent: None,
                    names: [(
                        s("v"),
                        vec![
                            Binding::Var {
                                kind: VarKind::Ctx,
                                sym: s("a.v"),
                                value: e.clone(),
                                ann: None,
                                scope: s("a"),
                            },
                            Binding::Import(s("b")),
                            Binding::Def(s("a.v")),
                            Binding::Param {
                                sym: s("p"),
                                ann: Some(e.clone()),
                                outer: s("a"),
                                role: Some("cls"),
                            },
                        ],
                    )]
                    .into(),
                },
            )]
            .into(),
            calls: vec![Call {
                site: 1,
                line: 2,
                owner: s("a"),
                ctx: "body",
                param: None,
                name: s("f"),
                func: e.clone(),
                args: vec![(ArgKey::Pos(0), e.clone()), (ArgKey::Kw(s("k")), e.clone())],
                scope: s("a"),
            }],
            elements: vec![Element {
                site: 2,
                line: 3,
                owner: s("a"),
                what: Expr::Str("b".into()),
                attributes: vec![(s("c"), e)],
                scope: s("a"),
            }],
            ..Default::default()
        }
    }

    #[test]
    fn a_pack_reads_back_the_same() {
        let ir = every_field();
        assert_eq!(unpack::<Ir>(&pack(&ir)), Some(ir));
    }

    #[test]
    fn numbered_names_pack_as_their_text() {
        let text = every_field();
        let Numbered { ir, names } = Numbered::of(&text);
        assert_eq!(names[ir.module], *"a");
        assert_eq!(unpack::<Ir>(&pack_named(&ir, &names)), Some(text));
        // One packer serves for many packs.
        let mut p = Packer::with(&names);
        for _ in 0..2 {
            ir.module.put(&mut p);
            assert_eq!(unpack::<String>(&p.take()), Some("a".to_string()));
        }
    }

    #[test]
    fn damaged_packs_never_panic() {
        let good = pack(&every_field());
        assert!((0..good.len()).all(|n| unpack::<Ir>(&good[..n]).is_none()));
        for i in 0..good.len() {
            for b in [0, 1, 0x7f, 0x80, 0xff] {
                let mut bad = good.clone();
                bad[i] = b;
                // It may still read as some other IR; it must only not panic or run away.
                let read = unpack::<Ir>(&bad);
                assert!(bad == good || read.as_ref() != Some(&Ir::default()));
            }
        }
    }
}
