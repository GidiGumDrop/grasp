//! Language-neutral intermediate representation extracted from a single source file: definitions,
//! scopes, bindings, calls, imports, references, and semantic facts. Expressions stay unresolved;
//! the linker resolves them across files.

mod pystr;
pub use pystr::PyStr;

use std::collections::{BTreeMap, BTreeSet};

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
    pub const SEMANTIC_MASK: u32 = (1 << 12) - 1;
    pub const AST_MASK: u32 = ((1 << 27) - 1) & !Self::GENERATED;
    pub const ALL: Want = Want((1 << 27) - 1);

    pub fn has(self, flag: u32) -> bool {
        self.0 & flag != 0
    }

    pub fn any_semantic(self) -> bool {
        self.0 & Self::SEMANTIC_MASK != 0
    }

    pub fn needs_ast(self) -> bool {
        self.0 & Self::AST_MASK != 0
    }

    pub fn from_predicates<'a>(preds: impl IntoIterator<Item = &'a str>) -> Want {
        let mut w = 0u32;
        for p in preds {
            w |= match p {
                "generated" => Self::GENERATED,
                "field_type" => Self::FIELD_TYPES | Self::LINK,
                "reexports" => Self::REEXPORTS,
                "dynamic" => Self::DYNAMIC,
                "discarded" => Self::DISCARDED,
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
                "imports" | "import_source" => Self::IMPORTS,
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
pub enum Expr {
    Name(String),
    Attr(Box<Expr>, String),
    /// The callee, the call's site number in its file, and its line.
    Call(Box<Expr>, u32, u32),
    Sub(Box<Expr>, Box<Expr>),
    Union(Vec<Expr>),
    List(Vec<Expr>),
    Dict(Vec<(Option<Expr>, Expr)>),
    Str(PyStr),
    Int(i128),
    /// An integer too large for i128, in decimal.
    BigInt(String),
    None,
    /// The interpolated expressions of an f-string.
    FStr(Vec<Expr>),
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
pub enum Binding {
    Var {
        kind: VarKind,
        sym: String,
        value: Expr,
        ann: Option<Expr>,
        scope: String,
    },
    Import(String),
    Def(String),
    Param {
        sym: String,
        ann: Option<Expr>,
        outer: String,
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
pub struct Scope {
    pub kind: ScopeKind,
    pub parent: Option<String>,
    pub names: BTreeMap<String, Vec<Binding>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: String,
    pub ann: Option<Expr>,
    pub role: Option<&'static str>,
    pub has_default: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Func {
    pub params: Vec<Param>,
    pub scope: String,
    pub cls: Option<String>,
    pub ret: Option<Expr>,
    pub prop: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Def {
    pub sym: String,
    pub kind: &'static str,
    pub line: u32,
    pub scope: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ArgKey {
    Pos(usize),
    /// A keyword, or `**` for `**kwargs`.
    Kw(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub site: u32,
    pub line: u32,
    pub owner: String,
    pub ctx: &'static str,
    pub param: Option<String>,
    pub name: String,
    pub func: Expr,
    pub args: Vec<(ArgKey, Expr)>,
    pub scope: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ref {
    pub owner: String,
    pub line: u32,
    pub ctx: &'static str,
    pub param: Option<String>,
    pub expr: Expr,
    pub scope: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    pub target: String,
    pub line: u32,
    pub nested: bool,
    pub local: String,
    pub source: String,
    /// Enclosing inline module when different from `Ir.module`.
    pub module: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Test {
    pub sym: String,
    pub collected: bool,
    pub strong: u32,
    pub weak: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Raise {
    pub owner: String,
    pub line: u32,
    pub in_handler: bool,
    pub expr: Expr,
    pub scope: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Compare {
    pub owner: String,
    pub line: u32,
    pub left: Vec<Expr>,
    pub right: Vec<Expr>,
    pub scope: String,
}

/// `a.b.c` read inside `owner`: three consecutive names of an attribute chain.
#[derive(Clone, Debug, PartialEq)]
pub struct Access {
    pub owner: String,
    pub line: u32,
    pub names: [String; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub sym: String,
    pub hash: String,
    pub size: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Catch {
    pub owner: String,
    pub line: u32,
    pub expr: Expr,
    pub scope: String,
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
pub struct Ir {
    pub path: String,
    pub module: String,
    /// Set when the file does not parse; nothing else is then filled in.
    pub error: Option<String>,
    pub lines: u32,
    pub defs: Vec<Def>,
    /// Class -> (its scope, its base expressions).
    pub bases: BTreeMap<String, (String, Vec<Expr>)>,
    pub funcs: BTreeMap<String, Func>,
    /// (decorated symbol, decorator, scope)
    pub decorators: Vec<(String, Expr, String)>,
    pub calls: Vec<Call>,
    pub refs: Vec<Ref>,
    pub imports: Vec<Import>,
    pub stars: Vec<String>,
    pub tests: Vec<Test>,
    pub raises: Vec<Raise>,
    pub compares: Vec<Compare>,
    pub access: Vec<Access>,
    pub bodies: Vec<Body>,
    pub mentioned: BTreeSet<String>,
    pub names: BTreeSet<String>,
    pub scopes: BTreeMap<String, Scope>,
    /// The language the file is written in: `python`, `rust`.
    pub lang: &'static str,
    /// Modules written inside the file (Rust's `mod x { .. }`), each with its glob imports.
    pub inline: BTreeMap<String, Vec<String>>,
    /// (type, scope, interface): `impl Trait for Type`, the trait evaluated in scope. The linker
    /// looks up methods through it as through a base class.
    pub implements: Vec<(String, String, Expr)>,
    /// A symbol's visibility, where the language declares it: `public`, `package`, `private`.
    pub visibility: Vec<(String, &'static str)>,
    /// File header declares it generated (`@generated`, `Code generated ... DO NOT EDIT.`).
    pub generated: bool,
    /// (owner, field_name, type_expr, scope)
    pub field_types: Vec<(String, String, Expr, String)>,
    /// (module, target, exported_name)
    pub reexports: Vec<(String, String, String)>,
    /// (line, site, kind): eval, reflection, dynamic_import, getattr, macro, unsafe, any.
    pub dynamic: Vec<(u32, u32, &'static str)>,
    /// (line, site) whose call result is thrown away.
    pub discarded: Vec<(u32, u32)>,
    pub catches: Vec<Catch>,
    /// (owner, line) where an error is propagated to the caller (`?`, `return ..., err`).
    pub propagates: Vec<(String, u32)>,
    /// (test_sym, how) for skipped tests.
    pub skipped: Vec<(String, &'static str)>,
    /// Intra-procedural data-flow edges.
    pub flows: Vec<Flow>,
    /// (fn_sym, method, canonical_path_key)
    pub routes: Vec<(String, String, String)>,
    /// (line, site, method, canonical_path_key)
    pub requests: Vec<(u32, u32, String, String)>,
    /// (from_sym, to_sym, kind): ffi, http, rpc.
    pub bindings: Vec<(String, String, &'static str)>,
}

impl Ir {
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
            self.mentioned = BTreeSet::new();
            self.names = BTreeSet::new();
        }
        if !want.has(Want::TESTS) {
            self.tests = Vec::new();
        }
        if !want.has(Want::DECORATORS) {
            self.decorators = Vec::new();
        }
    }
}
