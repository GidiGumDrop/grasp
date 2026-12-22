# GitHub Actions integration

The composite action in [action.yml](../action.yml) runs `grasp check` in CI, preserves its exit
code and JSON/SARIF output, writes a rich Markdown check summary to `$GITHUB_STEP_SUMMARY`, and
emits safe inline annotations on pull request diffs without requiring PR comment permissions.

## Quick start

The tagged example assumes v0.5.0 has been released. To try this branch from a checkout of grasp, use `uses: ./` for the action and select an available binary version.

Only `contents: read` is required. Because summaries use `$GITHUB_STEP_SUMMARY` and inline
annotations use GitHub Actions workflow commands (`::error`, `::warning`, `::notice`), workflows
do **not** need `pull-requests: write` or `issues: write`, and work cleanly on pull requests from
forks.

```yaml
name: grasp

on:
  pull_request:
  push:
    branches: [main]

permissions:
  contents: read

jobs:
  check:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0
      - uses: GidiGumDrop/grasp@v0.5.0
        with:
          version: v0.5.0
          base: ${{ github.event.pull_request.base.sha }}
```

`fetch-depth: 0` (or fetching the base commit explicitly) lets differential change rules such as
`no-deleted-tests` and `no-weakened-tests` inspect the PR base revision.

## What appears on pull requests

### Step summary (`GITHUB_STEP_SUMMARY`)

When `summary` is `"true"` (the default), [scripts/github_summary.py](../scripts/github_summary.py)
appends a Markdown report to `$GITHUB_STEP_SUMMARY` containing:

- **Verdict & exit code**: `Passed`, `Passed (with warnings)`, `Failed`, `Error`, or `Undecided`,
  with the exact `grasp` exit code (`0`, `1`, `2`, or `3`).
- **New findings**: grouped by rule (errors first, then warnings), showing severity, title,
  remediation (`fix`), rationale (`why`), repository-relative `path:line` locations, code snippets,
  and readable subjects.
- **Baseline progress**: count of accepted known findings (`accepted`) and baseline entries that
  are no longer triggered (`fixed`).
- **Skipped & undecided diagnostics**:
  - undecided places (`unknown`), labeled as blocking (`exit 3`) or non-blocking,
  - skipped differential rules (`not_run`) when `base` is not set,
  - vacuous rules (`vacuous`, `scope == 0`) and `parse_errors` (`exit 2`),
  - missing external facts (`missing_externals`, `exit 3`) and external warnings (`warnings`).
- **Timing & scope**: total runtime, phase breakdown (`parse`, `facts`, `rules`, `read`), files
  parsed, facts evaluated, and a collapsible per-rule scope table.

### Safe inline annotations

When `annotations` is `"true"` (the default), the helper emits workflow commands to stdout that
GitHub attaches inline on the PR **Files changed** view:

- `error` findings, parse errors, and vacuous rules emit `::error`.
- `warn`/`warning` findings, missing external facts, and blocking undecided places (`exit 3`) emit
  `::warning`.
- Other severities and non-blocking undecided places emit `::notice`.

Annotations are prioritized (errors before warnings and notices), capped by `max-annotations`
(default `20`), and capped at 10 per severity level to stay within GitHub Actions step limits.

## Inputs and outputs

### Inputs

| Input | Default | Description |
|---|---|---|
| `version` | `latest` | `grasp` release tag to install (for example `v0.5.0` or `latest`). |
| `rules` | `.grasp` | Path to the `.grasp` rules directory. |
| `base` | `""` | Git base revision for differential rules (for example `${{ github.event.pull_request.base.sha }}` or `origin/main`). |
| `profile` | `balanced` | CLI profile: `fast`, `balanced`, or `strict`. |
| `format` | `text` | Output format: `text`, `json`, `sarif`, or `gcc`. |
| `sarif-file` | `""` | If set, write SARIF 2.1.0 output to this path. |
| `facts` | `""` | Optional external JSONL facts file (for example from `grasp osv` or `grasp scip`). |
| `cache` | `"false"` | Reuse cached per-file state via `actions/cache@v4` (`"true"` or `"false"`). |
| `root` | `.` | Repository subdirectory to scan (prepended to annotation and summary locations). |
| `summary` | `"true"` | Append the Markdown check summary to `$GITHUB_STEP_SUMMARY` (`"true"` or `"false"`). |
| `annotations` | `"true"` | Emit safe workflow command annotations (`"true"` or `"false"`). |
| `max-annotations` | `"20"` | Maximum inline annotations emitted (capped at 10 per severity level). |

### Outputs

| Output | Description |
|---|---|
| `exit-code` | Exact `grasp check` exit code: `0` pass, `1` violation, `2` broken rules/options/parse error, `3` undecided. |

## Preserving JSON, SARIF, and exit status

- **Exit status**: the step always exits with `grasp check`'s exact exit code and writes it to
  `outputs.exit-code`.
- **`format: json`**: prints `grasp check --format json` verbatim to stdout while still writing
  `$GITHUB_STEP_SUMMARY` (set `annotations: "false"` if you want stdout to contain only JSON).
- **`format: sarif` / `sarif-file`**: writes authentic SARIF 2.1.0 from `grasp check --format sarif`
  and, when summaries or annotations are enabled, enriches the step summary with full baseline,
  timing, and diagnostic data.

To also upload results to GitHub Code Scanning:

```yaml
permissions:
  contents: read
  security-events: write

steps:
  - uses: actions/checkout@v4
    with:
      fetch-depth: 0
  - id: grasp
    uses: GidiGumDrop/grasp@v0.5.0
    continue-on-error: true
    with:
      version: v0.5.0
      base: ${{ github.event.pull_request.base.sha }}
      sarif-file: grasp.sarif
  - if: always()
    uses: github/codeql-action/upload-sarif@v3
    with:
      sarif_file: grasp.sarif
  - if: steps.grasp.outputs.exit-code != '0'
    env:
      GRASP_EXIT_CODE: ${{ steps.grasp.outputs.exit-code }}
    run: exit "$GRASP_EXIT_CODE"
```

Note that `continue-on-error: true` is only needed when you want a subsequent SARIF upload step to
run before failing the job; otherwise omit it and let `action.yml` fail the step directly.

## Caching and strict checks

- Setting `cache: "true"` restores and saves `$RUNNER_TEMP/grasp-cache` with `actions/cache@v4`.
  Because any job that can write to the cache could influence cached results, keep `cache: "false"`
  (or use `profile: strict`, which disables cache reuse and verifies `.grasp/rules.sha256`) for
  security-critical gates.
- External facts generated earlier in the job (for example `grasp osv report.json --out vulns.jsonl`)
  can be passed via `facts: vulns.jsonl`. Missing or stale facts cause `grasp` to exit `3`
  (undecided) and appear in the summary's **Skipped & undecided diagnostics** section.

## Security model

The action is designed to run safely on untrusted pull requests:

1. **No shell expression interpolation**: `action.yml` never interpolates `${{ ... }}` into `run:`
   blocks. All inputs are passed through step `env:` variables, the release tag is character-validated
   before download, and [scripts/github_summary.py](../scripts/github_summary.py) invokes `grasp`
   with `subprocess.run(..., shell=False)`.
2. **Workflow command hardening**: annotation properties (`file`, `title`) percent-encode `%`,
   `\r`, `\n`, `:`, and `,`; annotation bodies escape `%`, `\r`, and `\n` and collapse multi-line
   input; ANSI escapes, control characters, and Unicode bidi overrides are stripped; non-annotation
   log lines starting with `::` are neutralized.
3. **Path validation**: `file=` properties are only emitted for normalized, repo-relative paths
   inside the workspace; absolute paths, `..` traversal, and paths with control characters never
   populate `file=` or `line=`.
4. **Markdown & size safety**: untrusted text in `$GITHUB_STEP_SUMMARY` escapes HTML tags, table
   pipes, Markdown links/images, and dynamic code fences, and enforces bounded tables and a 512 KiB
   budget well under GitHub's 1 MiB step summary limit.

## Offline testing and local preview

Run the offline test suite (uses only Python stdlib and the local `target/release/grasp` binary):

```bash
python3 -m unittest -v scripts/test_github_summary.py
```

Preview a step summary locally from any `grasp check --format json` output:

```bash
grasp check --format json | python3 scripts/github_summary.py render --annotations
```
