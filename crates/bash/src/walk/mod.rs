//! Shell tree -> grasp IR. A command is a call, whatever runs it: `target` of `rm -f x` is `rm`,
//! that of a function its symbol. `source` is an import of everything the other script defines.

use crate::parse::{Kind, Node};
use crate::places::Places;
use grasp_ir::{
    ArgKey, Binding, Body, Call, Catch, Def, Flow, Func, Import, Ir, Names, Numbered, Param, Ref,
    ScopeKind, Sym, Test, VarKind, Want, file_kind, is_generated,
};
use grasp_syntax::tree::{Field, Sites};
use grasp_syntax::{hex8, quote};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

mod calls;
mod control;
mod failures;
mod values;
mod variables;
mod wrappers;

use variables::Declared;

type Expr = grasp_ir::Expr<Sym>;

/// A call by its line and its number in the file.
type Site = (u32, u32);

/// Who looks at whether a command failed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    /// Something does, or nobody can say.
    Used,
    /// Nothing but `set -e`, if that is on.
    Unused,
    /// Nothing, `set -e` or not: `local x=$(cmd)`.
    Lost,
}

/// What is known of the function being read.
#[derive(Default)]
struct Function {
    /// The names it declares as its own.
    locals: BTreeSet<String>,
    /// By place, the name an argument is given, and whether it may be left out.
    params: BTreeMap<usize, (Option<String>, bool)>,
    /// How many arguments were shifted away; None when that cannot be told.
    shifted: Option<usize>,
    /// Commands in it.
    size: u32,
    asserts: (u32, u32),
    skipped: bool,
}

pub(crate) struct Walk<'s> {
    src: &'s str,
    want: Want,
    ir: Ir<Sym>,
    names: Names,
    module: Sym,
    /// The function being read, or the module.
    owner: Sym,
    sites: Sites,
    function: Function,
    /// Where paths in it lead.
    places: Places,
    /// Its functions that run the command they are given.
    wrappers: wrappers::Wrappers,
    /// Global variables that have a definition.
    defined: BTreeSet<Sym>,
    /// Whether `set -e` and `set -o pipefail` are on.
    errexit: bool,
    pipefail: bool,
    is_test: bool,
}

impl<'s> Walk<'s> {
    /// Reads the tree into the empty `file`.
    pub fn run(file: Numbered, src: &'s str, root: Node, want: Want) -> Numbered {
        let Numbered { ir, names } = file;
        let module = ir.module;
        let shebang = ir.shebang.as_deref().unwrap_or("");
        let options = |word: &str| shebang.split(' ').skip(1).any(|w| has_letter(w, word));
        let mut w = Walk {
            src,
            errexit: options("e") || ir.path.ends_with(".bats"),
            pipefail: false,
            is_test: file_kind(&ir.path) == "test",
            places: Places::new(&ir.path),
            wrappers: wrappers::Wrappers::new(),
            want,
            module,
            owner: module,
            ir,
            names,
            sites: Sites::default(),
            function: Function::default(),
            defined: BTreeSet::new(),
        };
        w.ir.generated = want.has(Want::GENERATED) && is_generated(src.as_bytes());
        w.ir.new_scope(module, ScopeKind::Module, None);
        w.options(root);
        if src.contains("$@") || src.contains("${@") {
            wrappers::find(root, &mut w.wrappers);
        }
        w.list(root, Status::Used);
        Numbered {
            ir: w.ir,
            names: w.names,
        }
    }

    /// Which of the options about failing the script sets for itself.
    fn options(&mut self, n: Node) {
        for command in n.children().filter(|c| c.kind() == Kind::Command) {
            let mut words = command.children().filter(|w| w.kind() == Kind::Word);
            if words.next().map(Node::text) != Some("set") {
                continue;
            }
            for word in words.map(Node::text) {
                self.errexit |= word == "errexit" || has_letter(word, "e");
                self.pipefail |= word == "pipefail";
            }
        }
    }

    fn at(&self, site: Site) -> String {
        format!("at({},{},{})", quote(&self.ir.path), site.0, site.1)
    }

    fn in_function(&self) -> bool {
        self.owner != self.module
    }

    /// Record a definition.
    fn def(&mut self, n: Node, sym: Sym, kind: &'static str) {
        self.ir.defs.push(Def {
            sym,
            kind,
            line: n.line(),
            scope: self.module,
        });
    }

    fn define_function(&mut self, n: Node) {
        let Some(name) = n.get(Field::Name) else {
            return;
        };
        let name = crate::words::unquote(name.text());
        let is_bats = n.kind() == Kind::BatsTest;
        let sym = self.names.join(self.module, '.', &name);
        self.def(n, sym, "function");
        let short = self.names.get(&name);
        // Every function is global, wherever it is written.
        self.ir.bind(self.module, short, Binding::Def(sym));
        self.ir
            .new_scope(sym, ScopeKind::Function, Some(self.module));
        let before = (
            std::mem::replace(&mut self.owner, sym),
            std::mem::replace(
                &mut self.function,
                Function {
                    shifted: Some(0),
                    ..Function::default()
                },
            ),
        );
        if let Some(body) = n.get(Field::Body) {
            self.command(body, Status::Used);
            if self.want.has(Want::BODIES) {
                self.ir.bodies.push(Body {
                    sym,
                    hash: hex8(&Sha256::digest(body.text().as_bytes())),
                    size: self.function.size,
                });
            }
        }
        self.owner = before.0;
        let f = std::mem::replace(&mut self.function, before.1);
        let is_test = is_bats || self.is_test && name.starts_with("test");
        self.finish_function(sym, f, is_test);
    }

    fn finish_function(&mut self, sym: Sym, f: Function, is_test: bool) {
        let count = f.params.keys().next_back().map_or(0, |last| last + 1);
        let params = (0..count).map(|i| {
            let (name, has_default) = f.params.get(&i).cloned().unwrap_or_default();
            let name = name.unwrap_or_else(|| (i + 1).to_string());
            Param {
                name: self.names.get(&name),
                ann: None,
                role: None,
                has_default,
            }
        });
        let func = Func {
            params: params.collect(),
            scope: self.module,
            cls: None,
            ret: None,
            prop: false,
        };
        self.ir.funcs.insert(sym, func);
        if is_test && self.want.has(Want::TESTS) {
            self.ir.tests.push(Test {
                sym,
                collected: true,
                strong: f.asserts.0,
                weak: f.asserts.1,
            });
        }
        if is_test && f.skipped && self.want.has(Want::SKIPPED) {
            self.ir.skipped.push((sym, "skip"));
        }
    }
}

/// Whether `word` is options of one letter each, this one among them.
pub(crate) fn has_letter(word: &str, letter: &str) -> bool {
    let letters = word.strip_prefix('-').unwrap_or("");
    letters.contains(letter) && letters.bytes().all(|c| c.is_ascii_alphabetic())
}
