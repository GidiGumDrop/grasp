# Fact schema

Everything a rule can see. Extractors emit these; rules may only read them.
`At` is `at(Path, Line, N)`. Symbols are dotted strings: a module, then the item path
(`"pkg.mod.Class.method"`). Rust modules are the crate name from Cargo.toml, then the module path:
`src/lib.rs` is `crate`, `src/a/b.rs` is `crate.a.b`, an inline `mod t {}` in it `crate.a.b.t`;
`src/main.rs`, `src/bin/x.rs`, `tests/x.rs`, `examples/x.rs` and `benches/x.rs` are `crate.main`,
`crate.bin.x`, `crate.tests.x`, `crate.examples.x` and `crate.benches.x`. A method from an `impl`
belongs to its type, whichever file the `impl` is in.

| Fact | Meaning |
|---|---|
| `module(M, Path, Lang)` | a source file of module M, in language Lang (`python`, `rust`, `typescript`, `go`) |
| `lines(M, N)` | M has N lines |
| `within(M, Pkg)` | M is Pkg or inside it |
| `segment(M, S)` | S is one component of M (`.` for Python/Rust, `/` for TypeScript/Go) |
| `parse_error(Path)` | file could not be read (also fails the run) |
| `def(S, Kind, M, At)` | `class`, `function`, `method`, `variable`; Rust adds `struct`, `enum`, `union`, `interface` (a trait), `type`, `constant`, `field`, `variant`, `macro`. M is the module the definition is written in |
| `implements(T, I)` | type T implements trait I (Rust `impl I for T`) |
| `visibility(S, public\|package\|private)` | Rust: `pub`, `pub(crate)` and the like, or neither |
| `named(S, Short)` / `member(S, Parent)` | last component / enclosing symbol |
| `base(C, B)` | C directly inherits B (Rust: a trait's supertraits) |
| `param(F, I, P)` | I-th parameter of F is called P |
| `param_type(F, P, T)` / `var_type(V, T)` | resolved type |
| `param_ref(F, P, S)` | P's annotation or default mentions S |
| `decorated(S, D)` | S carries decorator D (Rust: attribute D, such as `derive` or `test`) |
| `imports(M, Target, At, top\|nested)` | import statement (Rust: `use`) |
| `import_source(M, Source, At)` | the module that import statement names: `X` in `from X import y` |
| `alias(M, Local, Target, At)` | M binds the import Target to the name Local |
| `ref(Owner, S, Ctx)` | Owner mentions S in its `header`, `param`, `decorator` or `body` |
| `call(At, Owner, Ctx, Name)` | a call site and the bare name called |
| `target(At, S)` | what it calls, resolved |
| `unresolved(At)` | **the target could not be resolved** |
| `on(At, S)` / `receiver(At, T)` | `x` in `x.f()`: its symbol / its type |
| `chain(At, Prev)` | the call runs on the result of call Prev, directly or through a local variable |
| `arg(At, Key, V)` | argument by index or keyword |
| `value(Var, V)` | what a module or class variable is set to |
| `optional(F, P)` | parameter P has a default |
| `raises(F, E, At, plain\|handler)` | F raises E, inside an `except` block or not. Rust: `panic!`, `todo!`, `unimplemented!`, `unreachable!`, `.unwrap()` and `.expect()` raise `std.panic` |
| `compares(F, A, B, At)` | a comparison with A (symbol or type) on one side and B on the other |
| `access(F, A, B, C, At)` | the attribute chain `C.B.A` |
| `body(F, Hash, Size)` | function body; Size counts statements and calls |
| `mentioned(Name)` | Name is used somewhere, in code or as a string |
| `word(Name, W)` / `last_word(Name, W)` | lower-case words of a CamelCase or snake_case name |
| `split(Name, Head, Last)` / `private(Name)` | `case_id` -> `case`, `id` / leading underscore |
| `test(T)` / `asserts(F, strong\|weak, N)` | collected tests / reachable assertions. Rust: `#[test]` functions; `assert_eq!`, `assert_ne!`, `assert!(a == b)` and `#[should_panic]` are strong, other `assert!` weak |
| `returns(F, T)` / `field_type(C, Name, T)` | declared return type / class or struct field type |
| `generated(M)` | file header marks it as generated code (`@generated`, `Code generated ... DO NOT EDIT`) |
| `reexports(M, Target, Name)` | M re-exports Target as Name (Rust `pub use`, TS `export {x} from`, Python `__init__.py`) |
| `dispatch(At, static\|virtual)` | whether a resolved call has one fixed target or several |
| `dynamic(At, Kind)` | unanalysable construct: `eval`, `getattr`, `dynamic_import`, `reflection`, `macro`, `unsafe`, `any` |
| `discarded(At)` | a call's return value is ignored (standalone statement or `_ = f()`) |
| `catches(F, E, At, reraises\|swallows\|handles)` | error/exception handler (`except`, `catch`, `match Err`, `if err != nil`) |
| `propagates(F, At)` | error returned to the caller (Rust `?`, Go `return ..., err`) |
| `skipped(T, How)` | skipped test (`skip`, `skipif`, `xfail`, `ignore`) |
| `flow(From, To, copy\|derived)` | intra- and inter-procedural value flow across `local/2`, `param/2`, `ret/1`, `result/1`, `input/2`, `field/2` |
| `route(F, Method, PathKey)` / `request(At, Method, PathKey)` | HTTP route / client call with canonical path key (`/users/{}`) |
| `binding(From, To, ffi\|http\|rpc)` | cross-language binding (e.g. PyO3 `#[pyclass]` / `#[pymethods]` / `#[pyfunction]`) |
| `was(Fact)` | the same fact in the `--base` revision |

Values `V`: `ref(S)`, `attr(Name)`, `str(S)`, `int(N)` (booleans are 0 and 1), `none`, `ellipsis`,
`result(At)`, `key(K)`, `key(K, K2)`, `unknown` (chosen by a caller), `other`.

# What a rule file must define

`rule(Id, error|warn)`, `title/2`, `why/2`, `fix/2`, `applies(Id, PathGlob)`, `scope(Id, X)` (what it
inspects; empty means the rule is broken) and `violation(Id, Subject, At)`.

Optional: `advice(Id)` (with `title`/`why`/`fix`/`applies`, shown only by `grasp spec`), `external(Pred, Arity)` (facts loaded from JSONL via `--facts FILE`), `unknown(Id, Subject, At)`, `on_unknown(Id, block)`, `exemplar(Id, Symbol)` (compliant code to show agents) and `exclude("glob")` (paths that are not part of the codebase, such as generated code).

Only facts and stratified rules with a single head atom are accepted: no choice, disjunction,
constraints, optimization, `#script` or `#include`. Tuples `(a, b)`, `(a,)`, `()`, pools under `not`
(expanded at rule level as in clingo), and stratified negated aggregates (`not #count{..} > 0`) are
supported.

Integer arithmetic (`+ - * / \ **`) works as in clingo: 32 bits, wrapping, `/` rounding towards
zero, and a rule instance whose arithmetic is undefined (`a+1`, `1/0`) does not exist. Variables
inside arithmetic must be bound elsewhere in the body; `Y = X+1` binds `Y`.

Body aggregates `#count`, `#sum`, `#min` and `#max` need a comparison, on either side:
`N = #count{ G : calls(F,G) }`, `#count{ F : def(F,function,M,_) } > 20`. Elements are
`Tuple : Condition`, several separated by `;`; the tuples form a set. `#sum` adds the integer first
elements and ignores the rest; an empty group is 0 (`#count`, `#sum`), `#sup` (`#min`) or `#inf`
(`#max`). Variables of the elements that also appear outside the aggregate group it, and must be
bound by the rest of the body. Recursion through an aggregate, `#sum+` and nested aggregates are
rejected. `grasp explain` shows how each rule is evaluated.

`<` and `>` order integers before constants before strings; strings compare by their text.
