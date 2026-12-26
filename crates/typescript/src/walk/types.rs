//! What a type says to the linker: the names in it, not its shape. The tree has a type's text.

use super::*;

/// Types that are read as what they hold: `await` and the like give that.
const TRANSPARENT: [&str; 7] = [
    "Awaited",
    "NonNullable",
    "Partial",
    "Promise",
    "PromiseLike",
    "Readonly",
    "Required",
];

/// The parts of `A | B & C`, or None if it is no such type but a function's or a choice.
fn parts(text: &str) -> Option<Vec<&str>> {
    let (mut depth, mut from, mut quote) = (0i32, 0, None);
    let mut out = vec![];
    let mut before = ' ';
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), _) => {
                if c == q && before != '\\' {
                    quote = None;
                }
            }
            (None, '"' | '\'' | '`') => quote = Some(c),
            (None, '>') if before == '=' => {
                if depth == 0 {
                    return None;
                }
            }
            (None, '(' | '[' | '{' | '<') => depth += 1,
            (None, ')' | ']' | '}' | '>') => depth -= 1,
            (None, '|' | '&') if depth == 0 => {
                out.push(&text[from..i]);
                from = i + 1;
            }
            (None, '?') if depth == 0 => return None,
            _ => {}
        }
        before = c;
    }
    out.push(&text[from..]);
    Some(
        out.into_iter()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect(),
    )
}

/// `A` and `B, C` of `A<B, C>`; all of a type without angles.
fn generic(text: &str) -> (&str, Option<&str>) {
    let inner = text.strip_suffix('>').and_then(|t| t.split_once('<'));
    inner.map_or((text, None), |(name, args)| (name.trim(), Some(args)))
}

impl Walk {
    /// The type a node holds, and every `any` in it.
    pub(super) fn ty_expr(&mut self, n: Node) -> Expr {
        if self.want.has(Want::DYNAMIC) {
            self.scan_any(n);
        }
        self.ty(n.text())
    }

    pub(super) fn scan_any(&mut self, n: Node) {
        if n.kind() == Kind::Any {
            self.ir.dynamic.push((n.line(), 0, "any"));
        }
        for k in n.children() {
            self.scan_any(k);
        }
    }

    /// The names in a type. One that has none, such as `string[]`, is its own text.
    pub(super) fn ty(&mut self, text: &str) -> Expr {
        let mut all: Vec<Expr> = match parts(text.trim()) {
            Some(parts) => parts.into_iter().map(|p| self.part(p)).collect(),
            None => vec![self.raw(text)],
        };
        match all.len() {
            1 => all.remove(0),
            _ => Expr::Union(all),
        }
    }

    fn raw(&mut self, text: &str) -> Expr {
        let words: Vec<&str> = text.split_whitespace().collect();
        Expr::Name(self.names.get(&words.join(" ")))
    }

    fn part(&mut self, text: &str) -> Expr {
        let text = text.strip_prefix("readonly ").map_or(text, str::trim);
        let inner = text.strip_prefix('(').and_then(|t| t.strip_suffix(')'));
        if let Some(inner) = inner {
            return grasp_syntax::deep(|| self.ty(inner));
        }
        let (name, args) = generic(text);
        let named = |p: &str| {
            let mut chars = p.chars();
            chars
                .next()
                .is_some_and(|c| c.is_alphabetic() || matches!(c, '_' | '$'))
                && chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | '$'))
        };
        if !name.split('.').all(|p| named(p.trim())) {
            return self.raw(text);
        }
        if let Some(args) = args.filter(|_| TRANSPARENT.contains(&name)) {
            return grasp_syntax::deep(|| self.ty(args));
        }
        let mut names = name.split('.').map(str::trim);
        let first = names.next().unwrap_or("");
        let mut out = Expr::Name(self.names.get(first));
        for name in names {
            out = Expr::Attr(Box::new(out), self.names.get(name));
        }
        out
    }
}
