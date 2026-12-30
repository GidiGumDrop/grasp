# Evidence and limitations

## Measurements on v0.8.1 (December 2026)

Rule packs live in [grasp-examples](https://github.com/GidiGumDrop/grasp-examples) (at `4963054`)
and are derived directly from each repository's own `AGENTS.md` (and `.agents/skills/` for tRPC).
No target source code is included in either repository. Each run used `grasp check --no-server`
with a cold cache, a repeat cached check, and a check after editing one source file.

| Repository | Lang | Parsed files | Rules in scope | Rules violated | Findings | First check | Repeat | After an edit |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| [caddyserver/caddy](https://github.com/caddyserver/caddy/tree/924e3b4) ([`caddy`](https://github.com/GidiGumDrop/grasp-examples/tree/main/caddy)) | Go | 407 | 7 | 5 / 7 | 114 | 0.26s, 28 MB | 0.04s, 8 MB | 0.08s, 11 MB |
| [colinhacks/zod](https://github.com/colinhacks/zod/tree/43ef188) ([`zod`](https://github.com/GidiGumDrop/grasp-examples/tree/main/zod)) | TypeScript | 368 | 4 | 3 / 4 | 418 | 0.21s, 21 MB | 0.02s, 8 MB | 0.03s, 8 MB |
| [astral-sh/uv](https://github.com/astral-sh/uv/tree/26bb5c7) ([`uv`](https://github.com/GidiGumDrop/grasp-examples/tree/main/uv)) | Rust | 810 | 6 | 6 / 6 | 1,055 | 0.51s, 31 MB | 0.08s, 13 MB | 0.11s, 17 MB |
| [trpc/trpc](https://github.com/trpc/trpc/tree/a2e9af9) ([`trpc`](https://github.com/GidiGumDrop/grasp-examples/tree/main/trpc)) | TypeScript | 657 | 5 | 3 / 5 | 330 | 0.27s, 15 MB | 0.03s, 7 MB | 0.04s, 8 MB |
| [GidiGumDrop/grasp](https://github.com/GidiGumDrop/grasp) ([`.grasp/`](../.grasp)) | Rust | 272 | 24 | 0 / 24 | 0 | 0.62s, 25 MB | 0.05s, 10 MB | 0.07s, 11 MB |

Rules that live only in prose leak even in active repositories, while machine-enforced rules stay clean
(for example, tRPC's `oxlint`-enforced `no-test-hooks`: 0 / 655 vs. prose-only `no-internal-optional-params`:
24 / 692, and grasp's own 24 active self-check rules at 0 / 24). Repo-specific cross-file invariants include
Caddy's `module-registers-in-init` and `no-context-in-struct`, Zod's `no-branch-on-schema-type`,
tRPC's `no-internal-optional-params`, and Polar's `endpoint-auth` and `no-session-commit`.

### Community pack precision on real repositories (December 2026)

All 10 [community packs](../community/README.md) (`django`, `go-http`, `nextjs`, `prisma`,
`pytest`, `react`, `react-19`, `requests`, `sqlalchemy`, `tokio`) were run against open-source
repositories and every finding was inspected. Highlights from newly added packs on `v0.8.1`:

- `nextjs` on [shadcn-ui/taxonomy](https://github.com/shadcn-ui/taxonomy/tree/298a8857c7128a0d121e7f699dfd729f23b3966d) (which pins Next.js 13): flagged `headers().get("Stripe-Signature")` in `app/api/webhooks/stripe/route.ts:10` (would break on a Next.js 15+ upgrade) and a raw `<img>` in `components/mdx-components.tsx:100` (0 findings on [vercel/commerce](https://github.com/vercel/commerce/tree/f7521d57d29f0eb3d23c1399cf9bb299d61fcd21)).
- `react` on [vercel/commerce](https://github.com/vercel/commerce/tree/f7521d57d29f0eb3d23c1399cf9bb299d61fcd21): caught `dangerouslySetInnerHTML` in `components/prose.tsx:5` (skipping `<script type="application/ld+json">`) and `<a target="_blank">` without `rel` in `components/welcome-toast.tsx:21` (0 findings on `react-redux` and `react-modal`).
- `prisma` on [prisma/prisma-examples](https://github.com/prisma/prisma-examples/tree/a39404ce1913bd81f99e1629f561343487743aeb): caught 2 interpolated `$executeRawUnsafe` calls across 811 files in 0.31s (0 findings on `taxonomy`).
- `pytest` on [psf/requests](https://github.com/psf/requests/tree/c184a0aa7339f34552864ca8adcd1b9b5191e9ea): caught 1 bare `pytest.raises(Exception)` (while allowing `with pytest.raises(Exception) as exc:` via value flow) and 3 `time.sleep` calls in tests (0 findings on `flask`).
- `tokio` on [seanmonstar/reqwest](https://github.com/seanmonstar/reqwest/tree/eb60d768112eb575dc3717c9d477bea85056c6ac): caught 1 `mpsc::unbounded_channel` in `src/blocking/client.rs:1471` (0 findings across 315 files of `tokio-rs/axum`).

## Where recent releases improved precision and workflow

- **Agent hooks report only the branch's own regressions, errors first** (`v0.8.1`): `--accept-base`,
  `base_branch("...").`, and file-scoped edit hooks stop coding agents from being nagged by
  pre-existing violations on `main`.
- **Cleaner convention learning on Go and polyglot repos** (`v0.8.1`): Go module ownership is read
  from `go.mod`, and learned rules are scoped strictly to the language that established them,
  eliminating false gateway rules.
- **JSX element and attribute facts** (`v0.8.1`): `element/3` and `attribute/3` (including `"**"`
  spread tracking) make React and Next.js rules possible without regexes or false alarms on spread
  props.
- **Private-repo CI visibility without GHAS** (`v0.8.0`): [action.yml](../action.yml) writes
  `$GITHUB_STEP_SUMMARY` tables and safe inline PR annotations with only `contents: read`.
- **Bash analysis** (`v0.7.0`): `crates/bash` and the built-in `bash` pack check shell scripts for
  unread piped downloads, unquoted `rm -r`, and `local x=$(cmd)` masking exit codes.

## Earlier studies (v0.1.0–v0.2.0)

### Recent PR precision (15 merged PRs, `HEAD` vs `HEAD~1`, v0.1.0)

Checked 3 latest merged code PRs per repository (`caddy`, `zod`, `uv`, `trpc`, `polar`):

- **11 / 15 PRs** introduced `0` findings and `0` false alarms.
- **2 / 15 PRs** (uv `#24115`, `#24105`) moved existing `.expect(...)` or nested `use` lines (`introduced == fixed`).
- **Zod `#6836`** (`4c2fdb5`): caught a real newly introduced `def.type === "nullable"` branch in `packages/zod/src/v4/core/compile.ts:454` (and 1 false alarm from `tests-assert` on a local `differential(...)` helper).
- **Polar `#18417`** (`f127190`): caught a real duplicate `get_sql_clause` method in `polar/meter/aggregation.py:148`, 2 moved lines, and 7 `queries-in-repository` hits in `polar/reducer/bucket_repository.py` (rule-glob gap: checks `repository.py`, not `*_repository.py`).

### Large-repository studies (Polar and gstack, v0.1.0–v0.2.0)

Target: [polarsource/polar](https://github.com/polarsource/polar) at `5c34d7c`, `server/` (2,238 Python files,
1,794,320 facts). [grasp-examples/polar](https://github.com/GidiGumDrop/grasp-examples/tree/main/polar) holds 47 rules derived from its `AGENTS.md`, review skills
and ADRs, with 164 good/bad/unknown fixtures. Polar's source code is **not** included in either repository.
What was left out, and why: [polar/README.md](https://github.com/GidiGumDrop/grasp-examples/blob/main/polar/README.md).

- Polar study (evaluation harness scripts are not included in this repository):
  - `endpoint-auth` vs the live FastAPI app: of 626 endpoints 65 are open; grasp
    flags 62, reports the other 3 as unknown, no false alarms. The rule was tuned against this oracle.
  - Seeded changes, 53 violations: 49 caught, 2 unknown, 2 missed. 9 benign edits, none flagged.
  - Semgrep on the 22 violations it has comparable rules for: 9 caught; grasp 19 plus 2 unknown.
  - Rust engine vs clingo on Polar (2.4M facts): identical on all 274,228 conclusions, and again with every seeded edit
    applied. First load 10s against 60s.
  - Incremental checks on Polar (2,471 Python files, 41 rules, 1,806 findings in v0.2.0): 1.53s / 54 MB first check,
    0.22s / 28 MB repeat, 0.33s / 36 MB after an edit.
- [garrytan/gstack](https://github.com/garrytan/gstack) ([`gstack`](https://github.com/GidiGumDrop/grasp-examples/tree/main/gstack), 3,211 TS/TSX files, 1,506,372 facts, v0.2.0):
  **15.74s / 377 MB** for a first check, before the cache.

## Known holes

- Missed: an edited expected value in a test, a write on a read session through an untyped helper.
- `endpoint-auth` proves an authenticator is reached, not that it rejects anonymous users or checks the right scope.
- Name resolution is flow-insensitive. Multiple types for one name are merged.
- Unused functions are found by name: one mention anywhere, even in a string, counts as a use. A use in a
  file grasp does not read, such as a template or MDX, does not.
- Cross-language symbol strings share one namespace (join through `module(M, _, Lang)` when two languages share a crate/package name).
- Run the enforcing check where the agent cannot write the rules, baseline, grasp or its cache (`--profile strict` verifies `rules.sha256`).
