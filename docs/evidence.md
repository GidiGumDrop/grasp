# Evidence and limitations

These measurements come from earlier builds. They provide historical context and have not been rerun for the current branch.

## Existing violations found across 5 repositories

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
- Performance recorded for v0.2.0:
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
