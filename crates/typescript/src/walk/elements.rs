//! JSX elements, and what their attributes are set to.

use super::*;

impl Walk {
    pub(super) fn element(&mut self, n: Node) {
        let Some(name) = n.get(Field::Name) else {
            return self.children(n);
        };
        // This and the calls in it have the same numbers whether or not a rule asks for elements:
        // `--base` compares them with a revision of which it may not.
        let site = self.sites.of(n);
        self.children(n);
        if self.want.has(Want::ELEMENTS) {
            let given = n.children().filter(|k| k.kind() == Kind::Attribute);
            let element = Element {
                site,
                line: n.line(),
                owner: self.at.owner,
                what: self.tag(name),
                attributes: given.filter_map(|a| self.attribute(a)).collect(),
                scope: self.at.look,
            };
            self.ir.elements.push(element);
        }
    }

    /// What an element is: `<a>` and `<my-a>` are the page's own and as a text, any other is
    /// something here.
    fn tag(&mut self, name: Node) -> Expr {
        let own = name.kind() != Kind::Access
            && (name.text().starts_with(|c: char| c.is_ascii_lowercase())
                || name.text().contains(['-', ':']));
        match own {
            true => Expr::Str(name.text().into()),
            false => self.expr(name),
        }
    }

    /// None for `{/* a comment */}`.
    fn attribute(&mut self, a: Node) -> Option<(Sym, Expr)> {
        let (name, value) = (a.get(Field::Name), a.get(Field::Value));
        let name = name.or(value).map(|_| name.map_or("**", Node::text))?;
        let value = match value {
            Some(v) if v.kind() == Kind::Quoted => Expr::Str(unquote(v.text()).into()),
            Some(v) => self.expr(v),
            // `<a hidden>` is `<a hidden={true}>`.
            None if a.text() == name => Expr::Int(1),
            // `<a b={}>` is a mistake.
            None => Expr::Unknown,
        };
        Some((self.names.get(name), value))
    }
}
