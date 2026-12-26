# Schema and language model

Facts are the contract between extractors and every rule. A rule does not need to know which
language it is reading: Python, Rust, TypeScript/JavaScript, Go, and Bash all map onto the same
predicates. See [FACTS.md](../FACTS.md) for the full predicate table.

## Design principles

| Goal | How the schema satisfies it |
|---|---|
| Speed | Per-file extraction depends only on that file, so unchanged files are skipped. Cross-file linking tracks read dependencies and re-links only affected dependents. Only facts that a rule matches are emitted; optional semantic extraction runs only when requested by a rule. |
| Determinism | Identities use dotted names and source-position call-site ranks rather than addresses or visit order. Identical trees produce identical facts byte for byte. |
| Multi-language | One predicate vocabulary spans Python, Rust, TypeScript/JavaScript, Go, and Bash. Each language has its own linker so similarly named modules never resolve into each other. |
| Extensible | Rules can define derived predicates, declare `external(Pred, Arity)` facts loaded from commit-checked JSONL files, and include spec-only `advice(Id)` items. |
| Fail-closed | Anything unresolvable or dynamic is emitted explicitly (`unresolved`, `dynamic`), and missing/stale external facts exit `3`. |

## Pipeline

```
extractor (a parser per language, per file) -> IR
linker (one per language)         -> resolved facts (target, types, implements, inter-procedural flow)
external JSONL / SCIP             -> external facts (commit-checked)
rules (.grasp/*.lp)               -> verdicts (`check`) and agent contract (`spec`)
```

`was(Fact)` wraps any schema fact from the `--base` revision for differential rules.

## Symbol identity

Symbols join the module name and item path with `.`. Where the module ends comes from facts
(`module(M, Path, Lang)`, `def`, `member`, `within`) rather than string parsing:

| Language | Module | Symbol |
|---|---|---|
| Python | `grasp.link` | `grasp.link.Linker.update` |
| Rust | `grasp_engine.eval` (crate, then module path) | `grasp_engine.eval.Engine.update` |
| Go | `github.com/acme/api/auth` (`go.mod` import path) | `github.com/acme/api/auth.Server.Close` |
| TypeScript | `src/api/client` (path without extension) | `src/api/client.Client.get` |
| Bash | `lib/log.sh` (path with extension) | `lib/log.sh.say`; a command is just `rm` |

For Rust, crate names come from `Cargo.toml` (`[lib] name`, else `[package] name` with `-` as `_`).
Inline `mod t {}` blocks are modules of their own. Methods from `impl` blocks attach to their type
regardless of file, and `def` records the module where the method is written.

If two languages in one repository share a module name (for example a Rust crate and Python package
both named `app`), their linkers stay separate; rules that must distinguish them join through
`module(M, _, Lang)`.

Places are `at(Path, Line, Site)`. Baseline identities use `(rule, subject, snippet)` without line
numbers so edits elsewhere do not invalidate accepted entries.

## Data flow

Values move between these nodes:

- `local(F, Name)` — a local variable or parameter inside `F`
- `param(F, I)` — `F`'s `I`-th parameter as seen by callers
- `ret(F)` — what `F` returns
- `result(At)` — the return value of the call at `At`
- `input(At, Key)` — the argument passed at `At`, by its index or its keyword
- `field(T, Name)` — field `Name` of type `T`

`flow(From, To, copy|derived)` records intra-procedural edges emitted by extractors and
inter-procedural edges (`input(At, K) -> param(F, K)` and `ret(F) -> result(At)`) added by the
linker for resolved calls. `flow` extraction runs only when a rule references `flow`.

Analysis limits: intra-procedural flow is flow-insensitive and fields are grouped by type. Both err
toward reporting possible flows rather than missing real ones.

## Advice (spec-only rules)

Non-checkable guidance from prose docs lives alongside checked rules as `advice(Id).` with `title`,
`why`, `fix`, and `applies`. `grasp spec` displays matching advice under *Not checked by grasp*;
`grasp check` ignores it.

## Cross-language boundaries

- `route(F, Method, PathKey)` and `request(At, Method, PathKey)` normalize path parameters
  (`/users/{id}`, `/users/:id`, `/users/${id}` → `/users/{}`).
- `binding(From, To, ffi|http|rpc)` links cross-language entries such as PyO3 `#[pyclass]`,
  `#[pymethods]`, and `#[pyfunction]` declarations.

## External facts and SCIP

`grasp` reads external facts from files and never executes commands named by a rule file:

- Declare `external(Pred, Arity).` in `.lp` rules.
- Pass `--facts FILE` containing JSON lines: optional `{"commit": "<sha>"}` header followed by
  `{"fact": "covered", "args": ["src/app.py", 120]}`.
- If a file's commit does not match `HEAD`, or a referenced external predicate is absent, `grasp`
  exits `3` (undecided).
- `grasp scip index.scip --out facts.jsonl` decodes `.scip` indexes directly in Rust and exports
  `scip_def/3` and `scip_ref/3` JSONL facts.

## Current limits

- Library taint summary packs are not shipped yet.
- Go interface method-set `implements` inference is not computed yet.
- Name resolution is flow-insensitive and merges multiple types assigned to one name.
- SCIP precision/recall evaluation across multiple real repositories is open.
