# grasp

[![CI](https://github.com/GidiGumDrop/grasp/actions/workflows/ci.yml/badge.svg)](https://github.com/GidiGumDrop/grasp/actions/workflows/ci.yml)

**Turn your `AGENTS.md` code rules into fast, deterministic checks coding agents have to pass.**

Prose rules drift because they have no exit code. **grasp** replaces them with `.lp` files that do two
jobs from one source: tell the agent what applies before it edits (`grasp spec`), and block it if it
breaks a rule (`grasp check`). Pure Rust, covering **Python**, **Rust**, **TypeScript/JavaScript**,
and **Go**.

Judgement calls and workflows that cannot be checked automatically stay beside them as `advice(Id).`,
which `grasp spec` displays under *Not checked by grasp*.

## Install (10 seconds)

Linux / macOS (`x86_64` and `aarch64`):

```bash
TAG=$(curl -fsSL https://api.github.com/repos/GidiGumDrop/grasp/releases/latest | sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p') && \
  case "$(uname -s)-$(uname -m)" in Linux-x86_64) T=x86_64-unknown-linux-gnu;; Linux-aarch64|Linux-arm64) T=aarch64-unknown-linux-gnu;; Darwin-arm64) T=aarch64-apple-darwin;; Darwin-x86_64) T=x86_64-apple-darwin;; esac && \
  mkdir -p ~/.local/bin && \
  curl -fsSL "https://github.com/GidiGumDrop/grasp/releases/download/${TAG}/grasp-${TAG}-${T}.tar.gz" | tar -xz -C ~/.local/bin --strip-components=1 "grasp-${TAG}-${T}/grasp"
```

Or via Cargo / Releases:

```bash
cargo install --git https://github.com/GidiGumDrop/grasp grasp-core
# or download an archive directly from https://github.com/GidiGumDrop/grasp/releases
```

## Quickstart (no need to write `.lp` by hand)

1. Bootstrap `.grasp/` in your repo (optionally pick starter packs):

```bash
grasp init --list-packs            # see built-in rule packs (tests, hygiene, security, cve, go-errors, fastapi)
grasp init --pack tests --pack security
grasp baseline                     # accept existing findings so only new violations fail
```

`grasp init` detects languages, existing linters (`ruff`, `eslint`, `oxlint`, `biome`, `clippy`,
`golangci-lint`, `semgrep`, `ast-grep`), and test layout, then prints a tailored prompt for your
coding agent so `grasp` complements them instead of duplicating them:

> Read `AGENTS.md` and `FACTS.md`. Turn 3 repo-specific code rules into `.grasp/*.lp` files, add one
> good and one bad fixture per rule under `.grasp/fixtures/<rule>/`, run `grasp test`, and keep
> anything that cannot be checked statically as `advice(Id).`.

2. Run it in your workflow (or wire up the hooks or MCP server below):

```bash
grasp spec  --path path/to/file.py # what an agent reads before editing a file
grasp check --base HEAD            # verify (exit 0 pass, 1 violation, 2 broken rules, 3 undecided)
grasp check --format sarif         # SARIF 2.1.0 for GitHub Code Scanning / PR annotations
grasp test                         # verify every rule catches its bad fixtures and passes its good ones
```

## What a rule looks like

Read `:-` as "if" and `.` as the end of the rule. Here is a cross-file rule from [grasp-examples/caddy](https://github.com/GidiGumDrop/grasp-examples/tree/main/caddy):
every Caddy module must be registered inside `func init()` in the same package.

```prolog
rule("module-registers-in-init", error).
title("module-registers-in-init", "Caddy modules must be registered in init()").
why("module-registers-in-init", "Every module must call caddy.RegisterModule() inside func init().").
fix("module-registers-in-init", "Add func init() { caddy.RegisterModule(MyModule{}) } in the same package.").
applies("module-registers-in-init", "*.go").

is_caddy_module(M, Parent) :- module(M, _, go), def(F, method, M, _), named(F, "CaddyModule"), member(F, Parent).
pkg_registers(M) :- module(M, _, go), def(Init, function, M, _), named(Init, "init"), call(_, Init, _, "RegisterModule").
scope("module-registers-in-init", Parent) :- is_caddy_module(_, Parent).
violation("module-registers-in-init", Parent, At) :- is_caddy_module(M, Parent), def(Parent, _, M, At), not pkg_registers(M).
```

Other commands:

```bash
grasp check --profile strict       # enforce rules.sha256, block on unknowns, fail on baseline
grasp check --format json          # structured findings with severity, title, why, fix, snippet
grasp check --format sarif         # SARIF 2.1.0 output for GitHub Code Scanning
grasp lock                         # write .grasp/rules.sha256 for tamper detection
grasp scip index.scip --out f.jsonl # convert a .scip index to external JSONL facts
grasp osv audit.json --out v.jsonl # convert OSV, cargo-audit, pip-audit, or npm audit JSON
grasp mcp                          # stdio MCP server exposing grasp_spec, grasp_check, grasp_test
```

### Reachable CVE checks (zero database bloat)

Instead of shipping a heavy vulnerability database, `grasp osv` converts scanner reports
(OSV-Scanner, `cargo audit --json`, `pip-audit --format json`, or `npm audit --json`) into
external JSONL facts (`vuln(Package, Id, Severity)`). Combined with `grasp init --pack cve`,
`grasp` only fails when your code actually imports a vulnerable package:

```bash
grasp init --pack cve
grasp osv report.json --out .grasp/vulns.jsonl
grasp check --facts .grasp/vulns.jsonl
```

The Rust binary reads **Python**, **Rust**, **TypeScript/JavaScript**, and **Go** via tree-sitter,
with one incremental linker per language.
`check` and `spec` talk to a per-repository background server (`grasp serve`) that keeps sessions warm
and enforces a memory cap (`GRASP_MAX_MEMORY_MB`, default `3500`). Use `--no-server` (or
`GRASP_NO_SERVER=1`) for one-shot runs.

CLI profiles (`--profile fast|balanced|strict`) control defaults for `--baseline-mode`
(`warn`, `error`, `ignore`, `ratchet`), `--max-memory-mb`, unknown blocking, and `--verify-rules`.
External facts declared with `external(Pred, Arity).` are loaded via `--facts FILE` (JSONL with an
optional `{"commit": "<sha>"}` header); missing or stale external facts exit `3` (undecided).

Rules live in `.grasp/` at the root of a repository, found the way git finds `.git`; `--rules DIR`
points elsewhere. A rules file can leave paths out of the codebase with `exclude("generated/*").`
See [FACTS.md](FACTS.md) for the schema, [docs/schema.md](docs/schema.md) for the
multi-language model, and [grasp-examples](https://github.com/GidiGumDrop/grasp-examples) for real-world rule packs.

## How grasp compares

Other tools solve pieces of this problem. **grasp** is the only one that turns one tested,
multi-language rule file into both pre-edit agent guidance (`grasp spec`) and a deterministic,
cross-file gate (`grasp check`).

| Tool | Cross-file / relational rules | Diff / change rules (`--base`) | Pre-edit agent spec (`spec`) | Rule fixtures (`test`) | Ratchet baseline | Languages | Agent-loop speed |
|---|---|---|---|---|---|---|---|
| **grasp** | Yes (`.lp` logic rules) | Yes | Yes | Yes | Yes | Python, Rust, TS/JS, Go | ~1s (Go/TS), <0.5s warm |
| `ast-grep` | No (single-file AST) | No | No | Yes | No | Many | Fast |
| `Semgrep` (OSS) | Limited (cross-file is Pro) | No | No | Yes | No | Many | Fast |
| `CodeQL` | Yes (QL over DB) | No | No | Yes | No | Many | Slow (minutes to build DB) |
| `fallow` | Fixed built-in checks | Yes (PR gate) | No | No | Yes | JS/TS only | Fast |
| `ratchet` | No (tool calls & regex) | No | No | Yes (`ok:`/`bad:`) | Yes | Harness-level | ~2 ms |
| `dependency-cruiser` / `ArchUnit` / `import-linter` | Imports only | No | No | No | Partial | One per tool | Fast |
| LLM reviewers (`AGENTS.md`, `gga`, CodeRabbit) | Probabilistic | Diff review only | Prose only | No | No | Any | Slow, token cost |

- **vs. `AGENTS.md` and LLM reviewers:** prose has no exit code, so agents drift and rationalize past rules. Keep `AGENTS.md` for judgement calls and let `grasp` enforce what can be checked.
- **vs. `ast-grep` and `Semgrep`:** great for single-file patterns and generic SAST, and you should keep using them for that. `grasp` covers repo-specific cross-file invariants and change rules (like catching deleted or weakened tests).
- **vs. `CodeQL`:** closest conceptually (relational facts + logic queries), built for async security audits rather than sub-second edits inside an agent loop.
- **vs. `ratchet` and `fallow`:** `ratchet` guards tool calls and markdown hygiene, while `fallow` ships fixed JS/TS checks. `grasp` lets you author custom relational rules across Python, Rust, TypeScript, and Go.

## Agent hooks, MCP, and GitHub Action

Run `grasp mcp` as a stdio MCP server in Claude Code, Codex, Cursor, or OpenCode to expose
`grasp_spec`, `grasp_check`, `grasp_test`, and `grasp_explain` as native tools (no shell glue).

In CI, use the included [action.yml](action.yml) to check PRs and upload SARIF 2.1.0 annotations:

```yaml
- uses: GidiGumDrop/grasp@v0.1.0
  with:
    base: origin/main
    sarif-file: grasp.sarif
```

To enforce rules while an agent edits code, wire [scripts/hook-edit](scripts/hook-edit) (post-edit
feedback) and [scripts/hook-stop](scripts/hook-stop) (full gate before finishing) into your agent
config. See [.claude/settings.json](.claude/settings.json) for the Claude Code hook layout:

```json
{
  "permissions": {
    "deny": ["Edit(**/.grasp/baseline.lp)", "Write(**/.grasp/baseline.lp)"]
  },
  "hooks": {
    "PostToolUse": [
      {
        "matcher": "Edit|Write|MultiEdit",
        "hooks": [{ "type": "command", "command": "\"$CLAUDE_PROJECT_DIR\"/scripts/hook-edit", "timeout": 60 }]
      }
    ],
    "Stop": [
      {
        "hooks": [{ "type": "command", "command": "\"$CLAUDE_PROJECT_DIR\"/scripts/hook-stop", "timeout": 900 }]
      }
    ]
  }
}
```

## grasp checks itself

grasp is developed under its own rules: [.grasp/](.grasp) holds 11 rules covering pure extractors,
quiet library crates, determinism, function/file size, dead and duplicated code, regression tests,
and tests that may not be deleted, skipped or weakened. They check `crates/*.rs` directly (excluding
generated tables).

- After every edit an agent hook runs `target/release/grasp check --errors-only`.
- Before committing or finishing, [scripts/gate](scripts/gate) must pass: `rustfmt`, `clippy`,
  `cargo test`, `target/release/grasp check`, `target/release/grasp test`, and the baseline growth
  check.
- [crates/core/tests/self_check.rs](crates/core/tests/self_check.rs) plants a violation of every
  rule in grasp's own code and checks that grasp catches it.

### Existing violations found across 5 repositories

Rule packs live in [grasp-examples](https://github.com/GidiGumDrop/grasp-examples) and are derived directly from each repository's own `AGENTS.md`
(and `.agents/skills/` for tRPC). No target source code is included in either repository.

| Repository | Lang | Source files | Rules in scope | Rules violated | Findings | Cold wall | Peak RSS |
|---|---|---:|---:|---:|---:|---:|---:|
| [caddyserver/caddy](https://github.com/caddyserver/caddy) ([`caddy`](https://github.com/GidiGumDrop/grasp-examples/tree/main/caddy)) | Go | 429 | 7 | 5 / 7 | 139 | 1.11s | 59.5 MB |
| [colinhacks/zod](https://github.com/colinhacks/zod) ([`zod`](https://github.com/GidiGumDrop/grasp-examples/tree/main/zod)) | TypeScript | 515 | 4 | 3 / 4 | 522 | 0.84s | 56.5 MB |
| [astral-sh/uv](https://github.com/astral-sh/uv) ([`uv`](https://github.com/GidiGumDrop/grasp-examples/tree/main/uv)) | Rust | 789 | 6 | 6 / 6 | 1,033 | 8.02s | 278.8 MB |
| [trpc/trpc](https://github.com/trpc/trpc) ([`trpc`](https://github.com/GidiGumDrop/grasp-examples/tree/main/trpc)) | TypeScript | 1,333 | 5 | 3 / 5 | 375 | 1.00s | 59.2 MB |
| [polarsource/polar](https://github.com/polarsource/polar) ([`polar`](https://github.com/GidiGumDrop/grasp-examples/tree/main/polar), `server/`) | Python | 2,471 | 41 | 29 / 41 | 1,806 | 12.68s | 425.1 MB |

Rules that live only in prose leak even in active repositories, while machine-enforced rules stay clean
(e.g., tRPC's `oxlint`-enforced `no-test-hooks`: 0 / 655 vs. prose-only `no-internal-optional-params`:
24 / 692). Repo-specific cross-file invariants include Caddy's `module-registers-in-init` and
`no-context-in-struct`, Zod's `no-branch-on-schema-type`, tRPC's `no-internal-optional-params`, and
Polar's `endpoint-auth` and `no-session-commit`.

### Recent PR precision (15 merged PRs, `HEAD` vs `HEAD~1`)

Checked 3 latest merged code PRs per repository using the rule packs above:

- **11 / 15 PRs** introduced `0` findings and `0` false alarms.
- **2 / 15 PRs** (uv `#24115`, `#24105`) moved existing `.expect(...)` or nested `use` lines (`introduced == fixed`).
- **Zod `#6836`** (`4c2fdb5`): caught a real newly introduced `def.type === "nullable"` branch in `packages/zod/src/v4/core/compile.ts:454` (and 1 false alarm from `tests-assert` on a local `differential(...)` helper).
- **Polar `#18417`** (`f127190`): caught a real duplicate `get_sql_clause` method in `polar/meter/aggregation.py:148`, 2 moved lines, and 7 `queries-in-repository` hits in `polar/reducer/bucket_repository.py` (rule-glob gap: checks `repository.py`, not `*_repository.py`).

## Evidence so far

Target: [polarsource/polar](https://github.com/polarsource/polar) at `5c34d7c`, `server/` (2,238 Python files,
1,794,320 facts). [grasp-examples/polar](https://github.com/GidiGumDrop/grasp-examples/tree/main/polar) holds 47 rules derived from its `AGENTS.md`, review skills
and ADRs, with 164 good/bad/unknown fixtures. Polar's source code is **not** included in either repository.
What was left out, and why: [polar/README.md](https://github.com/GidiGumDrop/grasp-examples/blob/main/polar/README.md).

- Earlier Polar study (evaluation harness scripts are not included in this repository):
  - `endpoint-auth` vs the live FastAPI app: of 626 endpoints 65 are open; grasp
    flags 62, reports the other 3 as unknown, no false alarms. The rule was tuned against this oracle.
  - Seeded changes, 53 violations: 49 caught, 2 unknown, 2 missed. 9 benign edits, none flagged.
  - Semgrep on the 22 violations it has comparable rules for: 9 caught; grasp 19 plus 2 unknown.
  - Rust engine vs clingo on Polar (2.4M facts): identical on all 274,228 conclusions, and again with every seeded edit
    applied. First load 10s against 60s.
- Performance of the current Rust binary:
  - Polar `server/` (47 rules, 1,794,320 facts): **12.29s / 436 MB** cold CLI (`--no-server`, two-phase
    streaming; `parse 5.8s · link 4.6s · rules 0.4s`), **194–201 ms** warm `grasp serve` repeat check.
  - [garrytan/gstack](https://github.com/garrytan/gstack) ([`gstack`](https://github.com/GidiGumDrop/grasp-examples/tree/main/gstack), 3,211 TS/TSX files, 1,506,372 facts):
    **15.74s / 377 MB** cold CLI (`parse 10.90s · link 2.82s · rules 0.71s`).
  - CPython stdlib 1-rule `module/3` (572 facts): **0.64s / 37 MB** cold.
  - `grasp` self-check (`--base HEAD~5`, ~67k facts): **0.55s / 51 MB** cold.

## Known holes

- Missed: an edited expected value in a test, a write on a read session through an untyped helper.
- `endpoint-auth` proves an authenticator is reached, not that it rejects anonymous users or checks the right scope.
- Name resolution is flow-insensitive. Multiple types for one name are merged.
- `no-dead-code` goes by name: one mention anywhere counts as a use.
- Cross-language symbol strings share one namespace (join through `module(M, _, Lang)` when two languages share a crate/package name).
- `tree-sitter-python` 0.25 does not yet support PEP 696 type parameter defaults (`class A[T = int]`).
- `tree-sitter-typescript` 0.23 rejects TypeScript `in`/`out` variance modifiers on interface type parameters (4 files in Zod, 2 in tRPC).
- Run the enforcing check where the agent cannot write the rules, baseline, grasp or its cache (`--profile strict` verifies `rules.sha256`).

## License

grasp is open source under the [Apache License, Version 2.0](LICENSE) (see [NOTICE](NOTICE)).
