//! JSX elements and their attributes.

use crate::emit::Out;
use crate::emit_calls::expr_path;
use crate::values::values;
use crate::{A, Expr, FileIr, Linker};

pub(crate) fn emit(lk: &mut Linker, o: &mut Out, ir: &FileIr) {
    let p = o.path().to_string();
    for e in &ir.elements {
        let at = A::At(&p, e.line, e.site);
        if o.w("element") {
            let component = lk.ev(&e.what, e.scope).named();
            // One that cannot be told is as it is written.
            let written = match &e.what {
                Expr::Str(s) => s.as_str().map(str::to_string),
                what => expr_path(lk, what),
            };
            let owner = lk.arg(e.owner);
            match (component, &written) {
                (Some(s), _) => o.push("element", &[at, owner, lk.arg(s)]),
                (None, Some(s)) => o.push("element", &[at, owner, A::Q(s)]),
                _ => {}
            }
        }
        if o.w("attribute") {
            for (name, x) in &e.attributes {
                for v in values(lk, x, e.scope) {
                    o.push("attribute", &[at, lk.arg(*name), lk.value(&p, &v)]);
                }
            }
        }
    }
}
