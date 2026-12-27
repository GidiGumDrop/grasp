# Fact schema

Everything a rule can see. Extractors emit these; rules may only read them.
`At` is `at(Path, Line, N)`. Symbols are dotted strings: a module, then the item path
(`"pkg.mod.Class.method"`). Rust modules are the crate name from Cargo.toml, then the module path:
`src/lib.rs` is `crate`, `src/a/b.rs` is `crate.a.b`, an inline `mod t {}` in it `crate.a.b.t`;
`src/main.rs`, `src/bin/x.rs`, `tests/x.rs`, `examples/x.rs` and `benches/x.rs` are `crate.main`,
`crate.bin.x`, `crate.tests.x`, `crate.examples.x` and `crate.benches.x`. A method from an `impl`
belongs to its type, whichever file the `impl` is in.

Python modules are named from the directory they are imported from: that of the nearest
`pyproject.toml`, `setup.cfg` or `requirements.txt`, so `backend/app/db.py` is `app.db`. A Go module is
a package, whichever of its files something is in. A shell script is a module by its path, `bin/x.sh`, and a
command has its own name: `rm`. [docs/bash.md](docs/bash.md) has more on scripts. In TypeScript `const f = () => ..` at the top of a
module is a function like any other, and Node's own modules have one name, with or without `node:`.

| Fact | Meaning |
|---|---|
| `module(M, Path, Lang)` | a source file of module M, in language Lang (`python`, `rust`, `typescript`, `go`, `bash`) |
| `file(Path, Kind, N)` | a source file of N lines; Kind is `code`, `test` (tests, fixtures and benchmarks), `example`, `component` (a `.vue`, `.svelte` or `.astro` file, of which only `mentioned` is read) or `generated` (its header says so) |
| `lines(M, N)` | a file of module M has N lines; a Go module is a package of several files, so prefer `file` |
| `within(M, Pkg)` | M is Pkg or inside it |
| `segment(M, S)` | S is one component of M (`.` for Python/Rust, `/` for TypeScript/Go/Bash) |
| `shebang(M, Text)` | the first line of a script without its `#!`: `/usr/bin/env bash` |
| `parse_error(Path)` | file could not be read (also fails the run) |
| `def(S, Kind, M, At)` | `class`, `function`, `method`, `variable`; Rust adds `struct`, `enum`, `union`, `interface` (a trait), `type`, `constant`, `field`, `variant`, `macro`; TypeScript and Go have those of them that they know. What an interface asks for is a `method` of it. M is the module the definition is written in |
| `implements(T, I)` | type T says it implements I (Rust `impl I for T`, TypeScript `class T implements I`). Go says so nowhere |
| `visibility(S, public\|package\|private)` | Rust: `pub`, `pub(crate)` and the like, or neither. TypeScript: exported or not, and what a class says of its members. Go: `public` for a capital letter, else `package` |
| `named(S, Short)` / `member(S, Parent)` | last component / enclosing symbol |
| `base(C, B)` | C directly inherits B (Rust: a trait's supertraits; Go: the types a struct or interface embeds) |
| `param(F, I, P)` | I-th parameter of F is called P |
| `param_type(F, P, T)` / `var_type(V, T)` | resolved type |
| `param_ref(F, P, S)` | P's annotation or default mentions S |
| `decorated(S, D)` | S carries decorator D (Rust: attribute D, such as `derive` or `test`) |
| `imports(M, Target, At, top\|nested)` | import statement (Rust: `use`) |
| `import_source(M, Source, At)` | the module that import statement names: `X` in `from X import y` |
| `imports_package(M, Pkg, At)` | the package that import takes something from, as its package manager names it: `lodash` for `lodash/get`, `requests` for `requests.adapters`; of a standard library, the part: `os/exec`, `std.process` |
| `alias(M, Local, Target, At)` | M binds the import Target to the name Local |
| `ref(Owner, S, Ctx)` | Owner mentions S in its `header`, `param`, `decorator` or `body` |
| `call(At, Owner, Ctx, Name)` | a call site and the bare name called |
| `target(At, S)` | what it calls, resolved |
| `unresolved(At)` | **the target could not be resolved** |
| `on(At, S)` / `receiver(At, T)` | `x` in `x.f()`: its symbol / its type |
| `chain(At, Prev)` | the call runs on the result of call Prev, directly or through a local variable. Bash: `b` in `a \| b` runs on `a` |
| `arg(At, Key, V)` | argument by index or keyword. Bash: options are keywords too, `"-r"` and `"-f"` for `-rf` |
| `unquoted(At, I)` | Bash: the I-th argument has a `$x` or `$(..)` in it that is not in quotes |
| `redirect(At, Op, V)` | Bash: the command reads from or writes to V: `">"`, `">>"`, `"2>"`, `"<"`, `"<<<"` |
| `element(At, Owner, S)` | JSX: Owner has an element here. S is a text for the page's own, `"a"` or `"my-tag"`, and the symbol for a component |
| `attribute(At, Name, V)` | JSX: what the element there sets an attribute to. `<a hidden>` sets it to 1. For `<a {...b}>` the name is `"**"`: nobody can say which are in it. Text is as it is written, `&amp;` and all |
| `value(Var, V)` | what a module or class variable is set to |
| `optional(F, P)` | parameter P has a default |
| `raises(F, E, At, plain\|handler)` | F raises E, inside an `except` block or not. Rust: `panic!`, `todo!`, `unimplemented!`, `unreachable!`, `.unwrap()` and `.expect()` raise `std.panic` |
| `compares(F, A, B, At)` | a comparison with A (symbol or type) on one side and B on the other |
| `access(F, A, B, C, At)` | the attribute chain `C.B.A` |
| `body(F, Hash, Size)` | function body; Size counts statements and calls |
| `mentioned(Name)` | Name is used somewhere, in code or in a string, other than where it is defined |
| `word(Name, W)` / `last_word(Name, W)` | lower-case words of a CamelCase or snake_case name, of a definition, parameter or anything called |
| `split(Name, Head, Last)` / `private(Name)` | `case_id` -> `case`, `id` / leading underscore |
| `test(T)` / `asserts(F, strong\|weak, N)` | collected tests / reachable assertions. TypeScript: checks of types count too (`Expect<..>`, `expectTypeOf`, `@ts-expect-error`, any test in a `.test-d.ts` file), and so does waiting for a `done` that the test is given. Go: a function that takes a `testing` type has them too. Rust: `#[test]` functions; `assert_eq!`, `assert_ne!`, `assert!(a == b)` and `#[should_panic]` are strong, other `assert!` weak |
| `returns(F, T)` / `field_type(C, Name, T)` | declared return type / class or struct field type |
| `generated(M)` | file header marks it as generated code (`@generated`, `Code generated ... DO NOT EDIT`) |
| `reexports(M, Target, Name)` | M re-exports Target as Name (Rust `pub use`, TS `export {x} from`, Python `__init__.py`). Name is `*` for all that is in Target |
| `dispatch(At, static\|virtual)` | whether a resolved call has one fixed target or several |
| `dynamic(At, Kind)` | unanalysable construct: `eval`, `getattr`, `dynamic_import`, `reflection`, `macro`, `unsafe`, `any` |
| `discarded(At)` | a call's return value is ignored (standalone statement, `_ = f()` or Rust's `let _ = f()`). Bash: nothing sees whether the command failed |
| `async(F)` / `awaited(At)` | F is `async`: calling it gives a coroutine, promise or future / the result of the call is awaited on the spot |
| `catches(F, E, At, reraises\|swallows\|explained\|handles)` | error/exception handler (`except`, `catch`, `match Err`, `if err != nil`, `cmd \|\| ..`). E is `any` where the handler names none that can be told. An empty one `swallows` the error, or is `explained` if a comment in it says why |
| `propagates(F, At)` | error returned to the caller (Rust `?`, Go `return ..., err`, Bash `\|\| return`) |
| `skipped(T, How)` | skipped test (`skip`, `skipif`, `xfail`, `ignore`), or in TypeScript `only`. The group around a test counts, as in `describe.skip` |
| `flow(From, To, copy\|derived)` | intra- and inter-procedural value flow across `local/2`, `param/2`, `ret/1`, `result/1`, `input/2`, `field/2`; an `input` has the index or the keyword that `arg` has |
| `route(F, Method, PathKey)` / `request(At, Method, PathKey)` | HTTP route / client call with canonical path key (`/users/{}`). F is the handler in Python, elsewhere the function that registers the route, or its module |
| `binding(From, To, ffi\|http\|rpc)` | cross-language binding (e.g. PyO3 `#[pyclass]` / `#[pymethods]` / `#[pyfunction]`) |
| `was(Fact)` | the same fact in the `--base` revision. A rule that depends on it is about change, and finds nothing without `--base`. In `violation(Id, Subject, was(At))` the place is one in that revision, for what is gone since |

Values `V`: `ref(S)`, `attr(Name)`, `str(S)`, `int(N)` (booleans are 0 and 1), `none`, `ellipsis`,
`result(At)`, `key(K)`, `key(K, K2)`, `unknown` (chosen by a caller), `other`.

# What a rule file must define

`rule(Id, error|warn)`, `title/2`, `why/2`, `fix/2`, `applies(Id, PathGlob)`, `scope(Id, X)` (what it
inspects; empty means the rule is broken) and `violation(Id, Subject, At)`.

Optional: `advice(Id)` (with `title`/`why`/`fix`/`applies`, shown only by `grasp spec`), `external(Pred, Arity)` (facts loaded from JSONL via `--facts FILE`), `unknown(Id, Subject, At)`, `on_unknown(Id, block)`, `exemplar(Id, Symbol)` (compliant code to show agents) `exclude("glob")` (paths that are not part of the codebase, such as generated code), `off(Id)` (do not check this rule) and `base_branch("dev")` (the branch that `--base auto` and the hooks compare with).

Only facts and stratified rules with a single head atom are accepted: no choice, disjunction,
constraints, optimization, `#script` or `#include`. Tuples `(a, b)`, `(a,)`, `()`, pools under `not`
(expanded at rule level as in clingo), and stratified negated aggregates (`not #count{..} > 0`) are
supported.

Integer arithmetic (`+ - * / \ **`) works as in clingo: 32 bits, wrapping, `/` rounding towards
zero, and a rule instance whose arithmetic is undefined (`a+1`, `1/0`) does not exist. Variables
inside arithmetic must be bound elsewhere in the body; `Y = X+1` binds `Y`. Rules that make new
values from their own without end, as in `n(X+1) :- n(X).`, are an error, and so are an interval of more than
1,000 numbers and a statement whose pools stand for more than 100,000 rules.

Body aggregates `#count`, `#sum`, `#min` and `#max` need a comparison, on either side:
`N = #count{ G : calls(F,G) }`, `#count{ F : def(F,function,M,_) } > 20`. Elements are
`Tuple : Condition`, several separated by `;`; the tuples form a set. `#sum` adds the integer first
elements and ignores the rest; an empty group is 0 (`#count`, `#sum`), `#sup` (`#min`) or `#inf`
(`#max`). Variables of the elements that also appear outside the aggregate group it, and must be
bound by the rest of the body. Recursion through an aggregate, `#sum+` and nested aggregates are
rejected. `grasp explain` shows how each rule is evaluated, and `grasp facts --path FILE` the facts of a
file.

`<` and `>` order integers before constants before strings; strings compare by their text.
