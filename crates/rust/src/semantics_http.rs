//! HTTP routes and requests.

use super::Semantics;
use crate::parse::{Kind, Node};
use crate::walk::exprs::string_content;
use grasp_ir::canonical_path;
use grasp_syntax::tree::Field;

/// The method a name stands for.
fn method(name: &str) -> Option<&'static str> {
    let methods = ["get", "post", "put", "patch", "delete", "head", "options"];
    methods.into_iter().find(|m| *m == name)
}

/// The methods of `get(a).post(b)`.
fn methods(handler: Node) -> Vec<&'static str> {
    let mut out = vec![];
    let mut at = Some(handler);
    while let Some(f) = at.and_then(|n| n.get(Field::Function)) {
        let name = f.get(Field::Field).or(f.get(Field::Name)).unwrap_or(f);
        out.extend(method(name.text()));
        at = f.get(Field::Value);
    }
    out.reverse();
    out
}

impl Semantics<'_> {
    /// `.route("/x", get(a))` and `client.get("https://x")`.
    pub(super) fn http(&mut self, n: Node) {
        let (Some(f), Some(args)) = (n.get(Field::Function), n.get(Field::Arguments)) else {
            return;
        };
        let first = args
            .first()
            .filter(|a| matches!(a.kind(), Kind::Str | Kind::RawStr));
        let Some(raw) = first.map(string_content) else {
            return;
        };
        if !raw.starts_with('/') && !raw.starts_with("http") {
            return;
        }
        let path = canonical_path(&raw);
        let of = f
            .get(Field::Value)
            .or(f.get(Field::Path))
            .map_or("", Node::text);
        let name = f
            .get(Field::Field)
            .or(f.get(Field::Name))
            .map_or("", Node::text);
        if name == "route" {
            let mut found = args.children().nth(1).map_or(vec![], methods);
            if found.is_empty() {
                found.push("get");
            }
            for m in found {
                let owner = self.names[self.owner].to_string();
                self.ir.routes.push((owner, m.into(), path.clone()));
            }
        } else if let Some(m) = method(name)
            && ["client", "Client::new()", "reqwest", "reqwest::blocking"]
                .iter()
                .any(|c| of.ends_with(c))
        {
            let site = self.found.sites.of(n);
            self.ir.requests.push((n.line(), site, m.into(), path));
        }
    }
}
