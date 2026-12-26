//! What only shell scripts have: files that commands read and write, pipes, words that are split,
//! names that come from the environment, and paths that depend on where a script runs.

use crate::emit::Out;
use crate::memo::{Kind, Res};
use crate::values::values;
use crate::{A, FileIr, Id, Linker};
use grasp_ir::Import;

pub(crate) fn emit(lk: &mut Linker, o: &mut Out, ir: &FileIr) {
    let p = o.path().to_string();
    if let Some(shebang) = ir.shebang.as_deref().filter(|_| o.w("shebang")) {
        o.push("shebang", &[lk.arg(ir.module), A::Q(shebang)]);
    }
    if o.w("chain") {
        for &(to, from) in &ir.chains {
            let [to, from] = [to, from].map(|(line, site)| A::At(&p, line, site));
            o.push("chain", &[to, from]);
        }
    }
    if o.w("unquoted") {
        for &(line, site, i) in &ir.unquoted {
            o.push("unquoted", &[A::At(&p, line, site), A::N(i)]);
        }
    }
    if o.w("redirect") {
        for (line, site, op, to) in &ir.redirects {
            for v in values(lk, to, ir.module) {
                let at = A::At(&p, *line, *site);
                o.push("redirect", &[at, lk.arg(*op), lk.value(&p, &v)]);
            }
        }
    }
}

/// Whether to leave out an import of a shell script: where a path may lead to several files,
/// those that are there count, or else the first.
pub(crate) fn is_other_place(lk: &mut Linker, ir: &FileIr, i: &Import<Id>) -> bool {
    let same = |j: &&Import<Id>| (j.line, j.source) == (i.line, i.source);
    if lk.is_module(i.target) {
        return false;
    }
    let mut places = ir.imports.iter().filter(same).map(|j| j.target);
    let first = places.clone().next() == Some(i.target);
    !first || places.any(|m| lk.is_module(m))
}

impl Linker {
    /// What a name is that no script defines: a variable of the environment or a command.
    pub(crate) fn outside(&mut self, name: Id) -> Res {
        let text = self.name(name);
        let Some(variable) = text.strip_prefix('$') else {
            return Res::of(name, Kind::Ext);
        };
        // `$DIR/run.sh`: only a script that is there is one.
        if let Some(path) = variable.strip_prefix('/') {
            let path = path.to_string();
            let path = self.sym(&path);
            return match self.is_module(path) {
                true => Res::of(path, Kind::Ext),
                false => Res::nothing(),
            };
        }
        if !variable.starts_with(|c: char| c == '_' || c.is_ascii_alphabetic()) {
            return Res::nothing();
        }
        let variable = format!("env.{variable}");
        Res::of(self.sym(&variable), Kind::Ext)
    }
}
