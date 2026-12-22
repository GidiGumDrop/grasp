# grasp

[![Indexed on TensorBlock MCP Index](https://mcp-index.tensorblock.co/v1/servers/github-gidigumdrop-grasp-5aea3a9e/badge.svg)](https://www.tensorblock.co/mcp/servers/github-gidigumdrop-grasp-5aea3a9e)

[![CI](https://github.com/GidiGumDrop/grasp/actions/workflows/ci.yml/badge.svg)](https://github.com/GidiGumDrop/grasp/actions/workflows/ci.yml)

**Turn your `AGENTS.md` code rules into fast, deterministic checks coding agents have to pass.**

Prose rules drift because they have no exit code. **grasp** replaces them with `.lp` files that do two
jobs from one source: tell the agent what applies before it edits (`grasp spec`), and block it if it
breaks a rule (`grasp check`). Pure Rust, covering **Python**, **Rust**, **TypeScript/JavaScript**,
and **Go**.

Judgement calls and workflows that cannot be checked automatically stay beside them as `advice(Id).`,
which `grasp spec` displays under *Not checked by grasp*.

## Install

```bash
curl -fsSL https://raw.githubusercontent.com/GidiGumDrop/grasp/main/install.sh | sh
# or: cargo install --git https://github.com/GidiGumDrop/grasp grasp-core
```

Linux and macOS, `x86_64` and `aarch64`. The script checks the download against the release's checksum.

## Start on the code you have

```bash
grasp init                         # rules for this codebase, made from what it does already
grasp connect claude git github    # have your coding agent, git and CI run them
```

There is nothing to configure or write first. This is `grasp init` on
[hono](https://github.com/honojs/hono):

```
Read 429 files of TypeScript

Rules that hold anywhere
  tests         deleted, skipped, weakened and empty tests
  errors        errors that disappear
  security      shell injection, eval, unsafe pickles, guessable tokens
  async         missing await, blocking calls in async code
  cleanup       unused and duplicated functions, breakpoints, todo!()

Learned from this code, which already does it
  layers        src/router imports nothing built on it
  processes     only in build/release-adapter
  prints        only in build/release-adapter, src/helper/dev, src/jsx/streaming and 2 more

Found today
  error    no-shell-injection       2  build/release-adapter.ts:22
  error    no-missing-await         4  src/helper/streaming/sse.ts:98
  error    no-swallowed-errors      6  adapters/ant/src/serve-static.ts:23
  warning  no-unused-functions      1  src/jsx/jsx-runtime.ts:47
  warning  tests-assert             1  src/hono.test.ts:579
  warning  no-duplicate-functions   2  adapters/lambda-edge/src/handler.ts:247

What these rules would have flagged
  2 of the last 59 commits
  ade16fe Merge pull request #5708 from honojs/v5 2 weeks ago
    no-deleted-tests src/adapter/cloudflare-pages/conninfo.test.ts:5  it('Should return the client IP from cf-connecting-ip...
    no-deleted-tests src/adapter/cloudflare-pages/conninfo.test.ts:20  it('Should return undefined when cf-connecting-ip hea...
    and 39 more
  5704c75 fix(mount): keep the malformed path guard in the built output (#5675) 4 weeks ago
    no-swallowed-errors src/utils/mount.ts:97  } catch {}

Ready: 19 rules in .grasp, made in 5.5s
16 findings accepted in baseline.lp: only new ones fail from now on.
```

It does four things:

1. **Installs the packs that fit** the languages and frameworks it finds, and leaves vendored and
   generated code out.
2. **Learns the conventions the code follows without exception** and writes them down as rules in
   `.grasp/learned.lp`, each with the evidence and with a good and a bad example: which parts the
   others are built on, which package is used through one module only, how classes are named, where
   programs are started and the environment is read.
3. **Accepts what breaks a rule today** in `.grasp/baseline.lp`, so that nothing old has to be fixed and
   only what is new fails.
4. **Replays the last commits** to show what the rules would have flagged. `grasp history` goes further
   back.

The rules are plain files in your repository, and yours to change: `off("rule").` in
`.grasp/settings.lp` turns one off. If you have an `AGENTS.md` or `CLAUDE.md`, `init` ends with a prompt
that has your agent turn the rules in it into checked ones.

| Pack | What it finds |
|---|---|
| `tests` | tests that were deleted, skipped, marked `only`, lost assertions or never had one |
| `errors` | handlers that catch everything and say nothing |
| `security` | shell commands built from values, `eval`, unsafe deserialization, disabled TLS, weak hashes, guessable tokens |
| `async` | coroutines and promises nobody awaits, blocking calls in async functions, directly or through a helper |
| `cleanup` | functions nothing uses, second copies of a function, breakpoints and `todo!()` |
| `go` | contexts stored in structs |
| `fastapi` | routes without authentication, and routes that lost it |
| `size` | long files and functions (not installed unless asked) |
| `cve` | vulnerable packages the code really imports (not installed unless asked) |

`grasp init --pack NAME` adds one later.

## Every day

```bash
grasp                              # where things stand
grasp check --base HEAD            # check the code, and what changed since HEAD
grasp spec --path src/app.py       # the rules for a file, for an agent before it edits
grasp rules                        # every rule and what it finds
grasp explain no-swallowed-errors  # one rule: its reason, its text, its examples, its findings
grasp baseline                     # accept today's findings
```

Findings are grouped by rule, errors last, with the verdict at the end:

```
error[no-session-commit]: Never call session.commit()
  polar/order/service.py:3941  await session.commit()
  fix: Remove the commit. Use `await session.flush()` if you need generated values.

Failed: 1 new error
41 rules in 0.50s, 1,809 known findings in the baseline, 6 more rules with --base REV
```

On a terminal this is coloured; `--color never` or `NO_COLOR=1` turns that off. `-v` shows every
finding and why its rule exists. `grasp check` exits with 0 when it passed, 1 when a rule is broken, 2
when the rules or options are invalid and 3 when something could not be decided.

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

To write your own, `grasp facts` lists all that a rule can ask about, `grasp facts --path FILE` shows
what grasp sees in a file, and `grasp test` checks every rule against its good and bad examples in
`.grasp/fixtures/`.

`grasp help` lists the other commands: `lock` and `--profile strict` notice changes to the rules,
`check --format sarif` writes SARIF 2.1.0 for GitHub Code Scanning, `scip` and `osv` turn other tools'
output into facts, and `mcp` serves agents that prefer tools to a shell.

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

The Rust binary reads **Python**, **Rust**, **TypeScript/JavaScript**, and **Go**, with one
incremental linker per language. Python is parsed by [Ruff](https://github.com/astral-sh/ruff)'s
parser, the others by grasp's own.

### Speed

A check saves what it worked out about each file. The next one parses only files that changed, and
works out again only what those files affect. The result is always the same as that of a check from
scratch; `--no-cache` runs one.

- The cache is in `~/.cache/grasp` (or `$XDG_CACHE_HOME/grasp`, or `$GRASP_CACHE_DIR`), up to 64
  files that can be deleted at any time. A new worktree starts from what another copy of the
  repository saved.
- Whoever can write to the cache can change what a check finds. Where a check must hold against the
  agent it checks, use `--no-cache` or `--profile strict`, which does without.
- The cache works on any machine with the same grasp release and rules, wherever the repository is.
  In CI, `cache: "true"` in the action keeps it between runs; elsewhere, keep or copy the directory
  `GRASP_CACHE_DIR` names.
- `grasp serve` keeps everything in memory instead, for the fastest checks after an edit on large
  repositories. It takes gigabytes there (`GRASP_MAX_MEMORY_MB`, default `3500`), so it runs only
  if you start it. `--no-server` or `GRASP_NO_SERVER=1` ignores a running one.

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
| **grasp** | Yes (`.lp` logic rules) | Yes | Yes | Yes | Yes | Python, Rust, TS/JS, Go | 0.02s to 0.6s after the first check |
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

## Agents, git and CI

`grasp connect` shows what runs grasp by itself, and `grasp connect NAME...` turns it on. It adds to the
files that are there and lists what it changed:

| Name | What it does |
|---|---|
| `claude` | hooks in `.claude/settings.json`: Claude Code hears of a broken rule right after the edit, cannot finish while one is broken, and cannot edit the baseline |
| `agents` | a section in `AGENTS.md` that tells every agent to read the rules before an edit and check after it |
| `git` | a pre-commit hook, or the lines to add where Husky, pre-commit or a hook of your own is there already |
| `github` | a workflow that checks each pull request against its base |

Agents that take MCP servers can run `grasp mcp`, which offers `grasp_spec`, `grasp_check`, `grasp_test`
and `grasp_explain`. The [GitHub action](action.yml) can also write SARIF for annotations on a pull
request:

```yaml
- uses: GidiGumDrop/grasp@v0.2.0
  with:
    base: origin/main
    sarif-file: grasp.sarif
```

## grasp checks itself

grasp is developed under its own rules: [.grasp/](.grasp) holds 26 rules covering pure extractors,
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

| Repository | Lang | Source files | Rules in scope | Rules violated | Findings (v0.1.0) | First check | Repeat | After an edit |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| [caddyserver/caddy](https://github.com/caddyserver/caddy) ([`caddy`](https://github.com/GidiGumDrop/grasp-examples/tree/main/caddy)) | Go | 429 | 7 | 5 / 7 | 139 | 0.10s, 15 MB | 0.02s, 7 MB | 0.04s, 9 MB |
| [colinhacks/zod](https://github.com/colinhacks/zod) ([`zod`](https://github.com/GidiGumDrop/grasp-examples/tree/main/zod)) | TypeScript | 515 | 4 | 3 / 4 | 522 | 0.07s, 13 MB | 0.02s, 7 MB | 0.03s, 8 MB |
| [astral-sh/uv](https://github.com/astral-sh/uv) ([`uv`](https://github.com/GidiGumDrop/grasp-examples/tree/main/uv)) | Rust | 789 | 6 | 6 / 6 | 1,033 | 0.34s, 31 MB | 0.07s, 14 MB | 0.08s, 17 MB |
| [trpc/trpc](https://github.com/trpc/trpc) ([`trpc`](https://github.com/GidiGumDrop/grasp-examples/tree/main/trpc)) | TypeScript | 1,333 | 5 | 3 / 5 | 375 | 0.09s, 12 MB | 0.02s, 7 MB | 0.03s, 8 MB |
| [polarsource/polar](https://github.com/polarsource/polar) ([`polar`](https://github.com/GidiGumDrop/grasp-examples/tree/main/polar), `server/`) | Python | 2,471 | 41 | 29 / 41 | 1,806 | 1.53s, 54 MB | 0.22s, 28 MB | 0.33s, 36 MB |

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
  - Measured on 4 shared cores with other work running. Against one-shot checks by v0.1.0: a repeat
    takes 96 to 99% less time and 83 to 95% less memory, a check after an edit 95 to 99% and 77 to
    93%, a first check 87 to 95% and 62 to 88%. About 5 MB is what any run takes. With the cache of
    another machine or an earlier CI run, a first check parses nothing: 0.04s to 0.50s and 7 to
    30 MB on the five above.
  - [garrytan/gstack](https://github.com/garrytan/gstack) ([`gstack`](https://github.com/GidiGumDrop/grasp-examples/tree/main/gstack), 3,211 TS/TSX files, 1,506,372 facts):
    **15.74s / 377 MB** for a first check, before the cache.

## Known holes

- Missed: an edited expected value in a test, a write on a read session through an untyped helper.
- `endpoint-auth` proves an authenticator is reached, not that it rejects anonymous users or checks the right scope.
- Name resolution is flow-insensitive. Multiple types for one name are merged.
- Unused functions are found by name: one mention anywhere, even in a string, counts as a use. A use in a
  file grasp does not read, such as a template or MDX, does not.
- Cross-language symbol strings share one namespace (join through `module(M, _, Lang)` when two languages share a crate/package name).
- Run the enforcing check where the agent cannot write the rules, baseline, grasp or its cache (`--profile strict` verifies `rules.sha256`).

## License

grasp is open source under the [Apache License, Version 2.0](LICENSE) (see [NOTICE](NOTICE)).
