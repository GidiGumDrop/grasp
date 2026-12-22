//! Language-neutral intermediate representation extracted from a single source file: definitions,
//! scopes, bindings, calls, imports, references, and semantic facts. Expressions stay unresolved;
//! the linker resolves them across files.

mod names;
pub mod pack;
mod pystr;
pub use names::{NameSet, Named, Names, Numbered, Sym, name_hash};
pub use pystr::PyStr;

use pack::{Pack, Unpack};
use std::collections::{BTreeMap, BTreeSet};

/// How an IR holds names: as text, or as numbers in a table beside it.
pub trait Name: Pack + Unpack {
    type Map<V: Pack + Unpack>: Pack + Unpack;
    type Set: Pack + Unpack;
}

impl Name for String {
    type Map<V: Pack + Unpack> = BTreeMap<String, V>;
    type Set = BTreeSet<String>;
}

/// Which optional facts rules actually read. Extractors skip or trim everything unset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Want(pub u32);

impl Want {
    pub const NONE: Want = Want(0);
    pub const GENERATED: u32 = 1 << 0;
    pub const FIELD_TYPES: u32 = 1 << 1;
    pub const REEXPORTS: u32 = 1 << 2;
    pub const DYNAMIC: u32 = 1 << 3;
    pub const DISCARDED: u32 = 1 << 4;
    pub const CATCHES: u32 = 1 << 5;
    pub const PROPAGATES: u32 = 1 << 6;
    pub const SKIPPED: u32 = 1 << 7;
    pub const FLOW: u32 = 1 << 8;
    pub const ROUTES: u32 = 1 << 9;
    pub const REQUESTS: u32 = 1 << 10;
    pub const BINDINGS: u32 = 1 << 11;
    pub const REFS: u32 = 1 << 12;
    pub const CALLS: u32 = 1 << 13;
    pub const ARGS: u32 = 1 << 14;
    pub const RAISES: u32 = 1 << 15;
    pub const COMPARES: u32 = 1 << 16;
    pub const ACCESS: u32 = 1 << 17;
    pub const BODIES: u32 = 1 << 18;
    pub const NAMES: u32 = 1 << 19;
    pub const TESTS: u32 = 1 << 20;
    pub const DECORATORS: u32 = 1 << 21;
    pub const DEFS: u32 = 1 << 22;
    pub const IMPORTS: u32 = 1 << 23;
    pub const BASES: u32 = 1 << 24;
    pub const PARAMS: u32 = 1 << 25;
    pub const LINK: u32 = 1 << 26;
    pub const ASYNC: u32 = 1 << 27;
    pub const SEMANTIC_MASK: u32 = ((1 << 12) - 1) | Self::ASYNC;
    pub const AST_MASK: u32 = ((1 << 28) - 1) & !Self::GENERATED;
    pub const ALL: Want = Want((1 << 28) - 1);

    pub fn has(self, flag: u32) -> bool {
        self.0 & flag != 0
    }

    pub fn needs_ast(self) -> bool {
        self.0 & Self::AST_MASK != 0
    }

    pub fn from_predicates<'a>(preds: impl IntoIterator<Item = &'a str>) -> Want {
        let mut w = 0u32;
        for p in preds {
            w |= match p {
                "generated" | "file" => Self::GENERATED,
                "field_type" => Self::FIELD_TYPES | Self::LINK,
                "reexports" => Self::REEXPORTS,
                "dynamic" => Self::DYNAMIC,
                "discarded" => Self::DISCARDED,
                "async" | "awaited" => Self::ASYNC,
                "catches" => Self::CATCHES | Self::LINK,
                "propagates" => Self::PROPAGATES,
                "skipped" => Self::SKIPPED,
                "flow" => Self::FLOW | Self::CALLS | Self::LINK,
                "route" => Self::ROUTES,
                "request" => Self::REQUESTS,
                "binding" => Self::BINDINGS,
                "ref" | "param_ref" => Self::REFS | Self::LINK,
                "call" => Self::CALLS,
                "target" | "unresolved" | "on" | "receiver" | "chain" | "dispatch" => {
                    Self::CALLS | Self::LINK
                }
                "arg" => Self::CALLS | Self::ARGS | Self::LINK,
                "raises" => Self::RAISES | Self::LINK,
                "compares" => Self::COMPARES | Self::LINK,
                "access" => Self::ACCESS,
                "body" => Self::BODIES,
                "mentioned" | "word" | "last_word" | "split" | "private" => {
                    Self::NAMES | Self::DEFS
                }
                "test" | "asserts" => Self::TESTS,
                "decorated" => Self::DECORATORS | Self::LINK,
                "def" | "named" | "member" | "visibility" => Self::DEFS,
                "var_type" | "value" => Self::DEFS | Self::LINK,
                "imports" | "import_source" | "imports_package" => Self::IMPORTS,
                "alias" => Self::IMPORTS | Self::LINK,
                "base" | "implements" => Self::BASES | Self::LINK,
                "param" | "optional" => Self::PARAMS,
                "param_type" => Self::PARAMS | Self::LINK,
                "returns" => Self::PARAMS | Self::LINK,
                _ => 0,
            };
        }
        Want(w)
    }
}

/// An unresolved expression.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr<N = String> {
    Name(N),
    Attr(Box<Expr<N>>, N),
    /// The callee, the call's site number in its file, and its line.
    Call(Box<Expr<N>>, u32, u32),
    Sub(Box<Expr<N>>, Box<Expr<N>>),
    Union(Vec<Expr<N>>),
    List(Vec<Expr<N>>),
    Dict(Vec<(Option<Expr<N>>, Expr<N>)>),
    Str(PyStr),
    Int(i128),
    /// An integer too large for i128, in decimal.
    BigInt(String),
    None,
    /// The interpolated expressions of an f-string.
    FStr(Vec<Expr<N>>),
    /// An annotated name with no value.
    Absent,
    Ellipsis,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VarKind {
    Var,
    /// Bound by `with .. as`.
    Ctx,
}

/// What a name in a scope is bound to.
#[derive(Clone, Debug, PartialEq)]
pub enum Binding<N = String> {
    Var {
        kind: VarKind,
        sym: N,
        value: Expr<N>,
        ann: Option<Expr<N>>,
        scope: N,
    },
    Import(N),
    Def(N),
    Param {
        sym: N,
        ann: Option<Expr<N>>,
        outer: N,
        role: Option<&'static str>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeKind {
    Module,
    Class,
    Function,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scope<N: Name = String> {
    pub kind: ScopeKind,
    pub parent: Option<N>,
    pub names: N::Map<Vec<Binding<N>>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param<N = String> {
    pub name: N,
    pub ann: Option<Expr<N>>,
    pub role: Option<&'static str>,
    pub has_default: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Func<N = String> {
    pub params: Vec<Param<N>>,
    pub scope: N,
    pub cls: Option<N>,
    pub ret: Option<Expr<N>>,
    pub prop: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Def<N = String> {
    pub sym: N,
    pub kind: &'static str,
    pub line: u32,
    pub scope: N,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ArgKey<N = String> {
    Pos(usize),
    /// A keyword, or `**` for `**kwargs`.
    Kw(N),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Call<N = String> {
    pub site: u32,
    pub line: u32,
    pub owner: N,
    pub ctx: &'static str,
    pub param: Option<N>,
    pub name: N,
    pub func: Expr<N>,
    pub args: Vec<(ArgKey<N>, Expr<N>)>,
    pub scope: N,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ref<N = String> {
    pub owner: N,
    pub line: u32,
    pub ctx: &'static str,
    pub param: Option<N>,
    pub expr: Expr<N>,
    pub scope: N,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Import<N = String> {
    pub target: N,
    pub line: u32,
    pub nested: bool,
    pub local: N,
    pub source: N,
    /// Enclosing inline module when different from `Ir.module`.
    pub module: Option<N>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Test<N = String> {
    pub sym: N,
    pub collected: bool,
    pub strong: u32,
    pub weak: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Raise<N = String> {
    pub owner: N,
    pub line: u32,
    pub in_handler: bool,
    pub expr: Expr<N>,
    pub scope: N,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Compare<N = String> {
    pub owner: N,
    pub line: u32,
    pub left: Vec<Expr<N>>,
    pub right: Vec<Expr<N>>,
    pub scope: N,
}

/// `a.b.c` read inside `owner`: three consecutive names of an attribute chain.
#[derive(Clone, Debug, PartialEq)]
pub struct Access<N = String> {
    pub owner: N,
    pub line: u32,
    pub names: [N; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Body<N = String> {
    pub sym: N,
    pub hash: String,
    pub size: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Catch<N = String> {
    pub owner: N,
    pub line: u32,
    pub expr: Expr<N>,
    pub scope: N,
    pub how: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Flow {
    pub from: String,
    pub to: String,
    pub kind: &'static str,
}

/// Normalise HTTP route/request templates (`/users/{id}`, `/users/:id`, `/users/${id}` -> `/users/{}`).
pub fn canonical_path(raw: &str) -> String {
    let base = raw.split('?').next().unwrap_or(raw);
    let mut parts = vec![];
    for seg in base.split('/') {
        if (seg.starts_with('{') && seg.ends_with('}'))
            || (seg.starts_with("${") && seg.ends_with('}'))
            || (seg.starts_with(':') && seg.len() > 1)
            || (seg.starts_with('<') && seg.ends_with('>'))
        {
            parts.push("{}");
        } else {
            parts.push(seg);
        }
    }
    let out = parts.join("/");
    if out.is_empty() { "/".into() } else { out }
}

/// What a file is for, by where it is and what it is called: `test`, `example` or `code`.
pub fn file_kind(path: &str) -> &'static str {
    const TESTS: [&str; 14] = [
        "test",
        "tests",
        "__tests__",
        "testing",
        "testdata",
        "test_utils",
        "__fixtures__",
        "fixtures",
        "__mocks__",
        "e2e",
        "spec",
        "bench",
        "benches",
        "benchmarks",
    ];
    let mut parts = path.rsplit('/');
    let name = parts.next().unwrap_or(path);
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let named = stem.starts_with("test_")
        || stem.ends_with("_test")
        || stem == "conftest"
        || stem.contains(".test")
        || stem.contains(".spec");
    let mut kind = "code";
    for dir in parts {
        if TESTS.contains(&dir) {
            return "test";
        }
        if matches!(dir, "examples" | "example") {
            kind = "example";
        }
    }
    if named { "test" } else { kind }
}

/// Whether the leading lines of a source file mark it as generated code.
pub fn is_generated(src: &[u8]) -> bool {
    let head = &src[..src.len().min(1024)];
    let text = String::from_utf8_lossy(head);
    text.lines().take(15).any(|l| {
        let lower = l.to_ascii_lowercase();
        lower.contains("@generated")
            || (lower.contains("code generated") && lower.contains("do not edit"))
            || lower.contains("auto-generated")
            || lower.contains("do not edit manually")
    })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ir<N: Name = String> {
    pub path: String,
    pub module: N,
    /// Set when the file does not parse; nothing else is then filled in.
    pub error: Option<String>,
    pub lines: u32,
    pub defs: Vec<Def<N>>,
    /// Class -> (its scope, its base expressions).
    pub bases: N::Map<(N, Vec<Expr<N>>)>,
    pub funcs: N::Map<Func<N>>,
    /// (decorated symbol, decorator, scope)
    pub decorators: Vec<(N, Expr<N>, N)>,
    pub calls: Vec<Call<N>>,
    pub refs: Vec<Ref<N>>,
    pub imports: Vec<Import<N>>,
    pub stars: Vec<N>,
    pub tests: Vec<Test<N>>,
    pub raises: Vec<Raise<N>>,
    pub compares: Vec<Compare<N>>,
    pub access: Vec<Access<N>>,
    pub bodies: Vec<Body<N>>,
    pub mentioned: N::Set,
    pub names: N::Set,
    pub scopes: N::Map<Scope<N>>,
    /// The language the file is written in: `python`, `rust`.
    pub lang: &'static str,
    /// Modules written inside the file (Rust's `mod x { .. }`), each with its glob imports.
    pub inline: N::Map<Vec<N>>,
    /// (type, scope, interface): `impl Trait for Type`, the trait evaluated in scope. The linker
    /// looks up methods through it as through a base class.
    pub implements: Vec<(N, N, Expr<N>)>,
    /// A symbol's visibility, where the language declares it: `public`, `package`, `private`.
    pub visibility: Vec<(N, &'static str)>,
    /// File header declares it generated (`@generated`, `Code generated ... DO NOT EDIT.`).
    pub generated: bool,
    /// (owner, field_name, type_expr, scope)
    pub field_types: Vec<(N, N, Expr<N>, N)>,
    /// (module, target, exported_name)
    pub reexports: Vec<(N, N, N)>,
    /// (line, site, kind): eval, reflection, dynamic_import, getattr, macro, unsafe, any.
    pub dynamic: Vec<(u32, u32, &'static str)>,
    /// (line, site) whose call result is thrown away.
    pub discarded: Vec<(u32, u32)>,
    /// Functions whose call gives a future, promise or coroutine.
    pub asyncs: Vec<N>,
    /// (line, site) whose call result is awaited on the spot.
    pub awaited: Vec<(u32, u32)>,
    pub catches: Vec<Catch<N>>,
    /// (owner, line) where an error is propagated to the caller (`?`, `return ..., err`).
    pub propagates: Vec<(N, u32)>,
    /// (test_sym, how) for skipped tests.
    pub skipped: Vec<(N, &'static str)>,
    /// Intra-procedural data-flow edges.
    pub flows: Vec<Flow>,
    /// (fn_sym, method, canonical_path_key)
    pub routes: Vec<(String, String, String)>,
    /// (line, site, method, canonical_path_key)
    pub requests: Vec<(u32, u32, String, String)>,
    /// (from_sym, to_sym, kind): ffi, http, rpc.
    pub bindings: Vec<(N, N, &'static str)>,
}

impl<N: Name<Set: Default>> Ir<N> {
    /// Drop fields that neither the linker nor any active rule reads, reclaiming memory per file
    /// before results leave the extractor worker thread.
    pub fn trim(&mut self, want: Want) {
        if !want.has(Want::REFS) {
            self.refs = Vec::new();
        }
        if !want.has(Want::CALLS) {
            self.calls = Vec::new();
        } else if !want.has(Want::ARGS) && !want.has(Want::FLOW) {
            for c in &mut self.calls {
                c.args = Vec::new();
            }
        }
        if !want.has(Want::RAISES) {
            self.raises = Vec::new();
        }
        if !want.has(Want::COMPARES) {
            self.compares = Vec::new();
        }
        if !want.has(Want::ACCESS) {
            self.access = Vec::new();
        }
        if !want.has(Want::BODIES) {
            self.bodies = Vec::new();
        }
        if !want.has(Want::NAMES) {
            self.mentioned = Default::default();
            self.names = Default::default();
        }
        if !want.has(Want::TESTS) {
            self.tests = Vec::new();
        }
        if !want.has(Want::DECORATORS) {
            self.decorators = Vec::new();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::file_kind;

    #[test]
    fn files_are_told_apart_by_place_and_name() {
        for (path, kind) in [
            ("src/a.py", "code"),
            ("src/latest.py", "code"),
            ("test_a.py", "test"),
            ("pkg/a_test.go", "test"),
            ("tests/helpers.py", "test"),
            ("src/a.test.ts", "test"),
            ("src/a.spec.tsx", "test"),
            ("examples/b/main.rs", "example"),
            ("examples/b/tests/main.rs", "test"),
            ("crates/x/benches/y.rs", "test"),
            ("src/contest/a.ts", "code"),
        ] {
            assert_eq!(file_kind(path), kind, "{path}");
        }
    }
}
