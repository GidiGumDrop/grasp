//! Parameters, call arguments and match patterns.

use super::*;

impl<'s> Lower<'s> {
    pub(super) fn arguments(&self, n: Option<Node>) -> Res<Arguments> {
        let mut a = Arguments::default();
        let Some(n) = n else { return Ok(a) };
        let (mut kwonly, mut positional, mut pos_defaults) = (false, vec![], vec![]);
        // What CPython refuses: a parameter without a default after one with, anything after
        // `**kw`, and a bare `*` with no keyword-only parameter after it.
        let (mut bare_star, mut after_kwarg) = (false, false);
        let bad = |what: &str| Err(format!("line {}: {what}", n.start_position().row + 1));
        for c in named(n) {
            if after_kwarg {
                return bad("parameters after **kwargs");
            }
            let double = c.kind() == "dictionary_splat_pattern"
                || (c.kind() == "typed_parameter"
                    && named(c)[0].kind() == "dictionary_splat_pattern");
            if double && bare_star {
                return bad("named parameters must follow a bare *");
            }
            let (arg, default) = match self.parameter(c)? {
                Part::One(arg, default) => (arg, default),
                Part::Vararg(arg) => {
                    a.vararg = Some(arg);
                    kwonly = true;
                    continue;
                }
                Part::Kwarg(arg) => {
                    a.kwarg = Some(arg);
                    after_kwarg = true;
                    continue;
                }
                Part::Star => {
                    kwonly = true;
                    bare_star = true;
                    continue;
                }
                Part::Slash => {
                    a.posonly.append(&mut positional);
                    continue;
                }
            };
            if kwonly {
                bare_star = false;
                a.kwonly.push(arg);
                a.kw_defaults.push(default);
            } else {
                if default.is_none() && !pos_defaults.is_empty() {
                    return bad("a parameter without a default follows one with a default");
                }
                positional.push(arg);
                pos_defaults.extend(default);
            }
        }
        if bare_star {
            return bad("named parameters must follow a bare *");
        }
        a.args = positional;
        a.defaults = pos_defaults;
        Ok(a)
    }

    /// One item of a parameter list.
    fn parameter(&self, c: Node) -> Res<Part> {
        let ident = |n: Node| -> String {
            let inner = named(n).into_iter().find(|c| c.kind() == "identifier");
            self.text(inner.unwrap_or(n)).to_string()
        };
        let plain = |name: String| Arg {
            name,
            annotation: None,
        };
        Ok(match c.kind() {
            "identifier" => Part::One(plain(self.text(c).into()), None),
            "default_parameter" | "typed_default_parameter" => Part::One(
                Arg {
                    name: self.text(req(c, "name")?).into(),
                    annotation: c
                        .child_by_field_name("type")
                        .map(|t| self.expr(t))
                        .transpose()?,
                },
                Some(self.expr(req(c, "value")?)?),
            ),
            "typed_parameter" => {
                let inner = named(c)[0];
                let arg = Arg {
                    name: ident(inner),
                    annotation: Some(self.expr(req(c, "type")?)?),
                };
                match inner.kind() {
                    "list_splat_pattern" => Part::Vararg(arg),
                    "dictionary_splat_pattern" => Part::Kwarg(arg),
                    _ => Part::One(arg, None),
                }
            }
            "list_splat_pattern" => Part::Vararg(plain(ident(c))),
            "dictionary_splat_pattern" => Part::Kwarg(plain(ident(c))),
            "keyword_separator" => Part::Star,
            "positional_separator" => Part::Slash,
            k => return Err(format!("unsupported parameter `{k}`")),
        })
    }

    pub(super) fn call_args(
        &self,
        n: Node,
        args: &mut Vec<Expr>,
        kws: &mut Vec<Keyword>,
    ) -> Res<()> {
        let (mut keyword, mut double) = (false, false);
        let line = n.start_position().row + 1;
        for c in named(n) {
            match c.kind() {
                "keyword_argument" => keyword = true,
                "dictionary_splat" => double = true,
                "list_splat" if double => return Err(format!("line {line}: *args after **kwargs")),
                "list_splat" => {}
                _ if keyword || double => {
                    return Err(format!("line {line}: positional argument after keyword"));
                }
                _ => {}
            }
            match c.kind() {
                "keyword_argument" => kws.push(Keyword {
                    arg: Some(self.text(req(c, "name")?).into()),
                    value: self.expr(req(c, "value")?)?,
                }),
                "dictionary_splat" => kws.push(Keyword {
                    arg: None,
                    value: self.expr(named(c)[0])?,
                }),
                _ => args.push(self.expr(c)?),
            }
        }
        Ok(())
    }

    pub(super) fn pattern(&self, n: Node) -> Pattern {
        let cs = named(n);
        let capture = |name: &str| match name {
            "_" => Pattern::Binds(None, None),
            s => Pattern::Binds(Some(s.to_string()), None),
        };
        match n.kind() {
            "case_pattern" if cs.len() == 1 => self.pattern(cs[0]),
            "dotted_name" if cs.len() == 1 => capture(self.text(cs[0])),
            "identifier" => capture(self.text(n)),
            "splat_pattern" if self.text(n).starts_with("**") => Pattern::Other(vec![]),
            "splat_pattern" => match cs.first() {
                Some(id) => capture(self.text(*id)),
                None => Pattern::Binds(None, None),
            },
            "as_pattern" => {
                let name = cs.last().map(|c| self.text(*c).to_string());
                let sub = cs.first().map(|c| Box::new(self.pattern(*c)));
                Pattern::Binds(name, sub)
            }
            "keyword_pattern" => match cs.last() {
                Some(v) => self.pattern(*v),
                None => Pattern::Other(vec![]),
            },
            "class_pattern" | "union_pattern" | "list_pattern" | "tuple_pattern"
            | "case_pattern" => {
                let subs = cs
                    .iter()
                    .filter(|c| c.kind() != "dotted_name" || n.kind() != "class_pattern");
                Pattern::Other(subs.map(|c| self.pattern(*c)).collect())
            }
            "dict_pattern" => {
                let mut c = n.walk();
                let values: Vec<Node> = n.children_by_field_name("value", &mut c).collect();
                Pattern::Other(values.into_iter().map(|v| self.pattern(v)).collect())
            }
            _ => Pattern::Other(vec![]),
        }
    }
}

/// A parameter list item: a parameter and its default, `*args`, `**kwargs`, a bare `*` or `/`.
enum Part {
    One(Arg, Option<Expr>),
    Vararg(Arg),
    Kwarg(Arg),
    Star,
    Slash,
}
