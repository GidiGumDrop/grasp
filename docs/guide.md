# Using grasp

## Start on the code you have

```bash
grasp scan                         # try the default rules without writing to your repo
grasp init                         # rules for this codebase, made from what it does already
grasp connect claude git github    # have your coding agent, git and CI run them
```

Historical example from v0.2 with `grasp init` on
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
| `bash` | downloads that are run unread, `rm -r` without quotes, failures that `local x=$(cmd)` hides |
| `fastapi` | routes without authentication, and routes that lost it |
| `size` | long files and functions (not installed unless asked) |
| `cve` | vulnerable packages the code really imports (not installed unless asked) |

`grasp init --pack NAME` adds one later.

## Preview and adopt

`grasp scan` runs the default packs and convention discovery in a temporary directory.
It ignores existing rules and baselines, cleans up on exit, and returns zero for a completed
preview even when there are findings. Use `--commits 0` to skip history, or `--commits N`
to change the default limit of 60. The initial history preview has an eight-second budget.
Use `grasp history` after setup for longer runs. History compares first-parent commits and
shows newly introduced errors. A shallow checkout limits what it can see.

Review the scope and the examples in `.grasp/learned.lp` after running `grasp init`.
The module names in its suggested fixes come from the generated rules. For an existing
installation, compare a fresh `grasp init --rules DIR` in an empty directory outside the
repository before adopting new defaults. Keep local changes.

## Editor diagnostics

Run `grasp check --format gcc --base auto` from the project root to feed a compiler
diagnostics list. Each finding occupies one line, with its path, source line, severity,
rule ID and suggested fix. The usual exit codes and baseline still apply.

In Vim or Neovim, run the following from the project root. Use `:cnext` and `:cprev`
to visit each finding. In Emacs, pass the same command to `M-x compile`.

```vim
:cexpr system('grasp check --format gcc --base auto')
:copen
```

## Every day

```bash
grasp                              # where things stand
grasp check --base auto            # include changes since the branch split from main
grasp check --base HEAD            # check the code, and what changed since HEAD
grasp spec --path src/app.py       # the rules for a file, for an agent before it edits
grasp rules                        # every rule and what it finds
grasp explain no-swallowed-errors  # one rule: its reason, its text, its examples, its findings
grasp test --rule no-eval          # check one rule against its fixtures
grasp baseline                     # accept today's findings
```

### Agent context and change checks

`grasp spec --path FILE --compact` prints one entry per matching rule or piece of advice.
It ranks findings on the file, project conventions, specific globs and test guidance first.
`--budget 100` limits the response to 100 whitespace-separated words, omitting whole
entries. The full spec includes explanations and available examples. Use the full spec
when deciding whether a change complies. Budget limits never limit enforcement.

`grasp check --base auto` compares with the merge base of HEAD and the default branch
(remote first, then local), falling back to HEAD. The default branch is the one `origin/HEAD`
names. Where work is merged into another one, say so once for everyone, in
`.grasp/settings.lp`: `base_branch("dev").` The hooks and `grasp connect` read it too. Without a commit it runs only the
current-tree rules. Pass `--base REV` to choose another revision. Plain `grasp check`
still checks the working tree alone. New agent instructions use auto, as does the MCP
check tool by default. Existing customized instructions are left alone. To update one,
change its check command to `grasp check --base auto`.

The hooks of Claude Code compare in the same way. After an edit, rules about change, such as
`no-deleted-tests`, report only the file that was edited; before Claude finishes, all files. The
errors come first there.

At a terminal, findings are grouped by rule, errors last, with the verdict at the end:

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

### Check imports against a vulnerability report

Instead of shipping a heavy vulnerability database, `grasp osv` converts scanner reports
(OSV-Scanner, `cargo audit --json`, `pip-audit --format json`, or `npm audit --json`) into
external JSONL facts (`vuln(Package, Id, Severity)`). Combined with `grasp init --pack cve`,
`grasp` only fails when your code actually imports a vulnerable package:

```bash
grasp init --pack cve
grasp osv report.json --out .grasp/vulns.jsonl
grasp check --facts .grasp/vulns.jsonl
```

The Rust binary reads **Python**, **Rust**, **TypeScript/JavaScript**, **Go**, and **Bash**, with one
incremental linker per language. Python is parsed by [Ruff](https://github.com/astral-sh/ruff)'s
parser, the others by grasp's own.

### Speed

A check saves what it worked out about each file. The next one parses only files that changed, and
works out again only what those files affect. Use `--no-cache` to check from scratch.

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

CLI profiles (`--profile fast|balanced|strict`) control defaults for `--baseline-mode`,
`--max-memory-mb`, unknown blocking, and `--verify-rules`. The baseline mode `ratchet`, also called
`warn`, fails on errors that are not in the baseline. `error`, also called `ignore`, fails on all of them, as
`strict` does.
External facts declared with `external(Pred, Arity).` are loaded via `--facts FILE` (JSONL with an
optional `{"commit": "<sha>"}` header); missing or stale external facts exit `3` (undecided).

Rules live in `.grasp/` at the root of a repository, found the way git finds `.git`; `--rules DIR`
points elsewhere. A rules file can leave paths out of the codebase with `exclude("generated/*").`
See [FACTS.md](../FACTS.md) for the schema, [docs/schema.md](schema.md) for the
multi-language model, and [grasp-examples](https://github.com/GidiGumDrop/grasp-examples) for real-world rule packs.

## Agents, git and CI

`grasp connect` shows what runs grasp by itself, and `grasp connect NAME...` turns it on. It adds to the
files that are there and lists what it changed:

| Name | What it does |
|---|---|
| `claude` | hooks in `.claude/settings.json`: Claude Code hears of a broken rule right after the edit, cannot finish while one is broken, and cannot edit the baseline. It hears only of what its branch broke, not of what `main` has already |
| `cursor` | `.cursor/rules/grasp.mdc` (`alwaysApply: true`) and a `grasp` stdio MCP server entry in `.cursor/mcp.json` |
| `codex` | a section in `AGENTS.md` and a `[mcp_servers.grasp]` entry in `.codex/config.toml` |
| `copilot` | a section in `.github/copilot-instructions.md` telling GitHub Copilot to read and check `.grasp/` rules |
| `agents` | a section in `AGENTS.md` that tells every agent to read the rules before an edit and check after it |
| `mcp` | adds a `grasp` stdio MCP server entry to `.mcp.json` without rewriting existing servers or formatting |
| `git` | a pre-commit hook, or the lines to add where Husky, pre-commit or a hook of your own is there already |
| `github` | a workflow that checks each pull request against its base, writing a step summary and inline PR annotations |
| `gitlab` | prints a job for you to add to `.gitlab-ci.yml`, which checks each merge request against its base |

`.claude/settings.json` is shared, so the hooks do nothing for someone who has not installed grasp. If
grasp 0.8.0 or older wrote yours, run `grasp connect claude` once more to replace them.

Run `grasp mcp` as a stdio server in an MCP client (or let `grasp connect mcp`, `cursor`, or `codex`
register it for you). Each tool accepts a JSON object.

| Tool | Example arguments | Result |
| --- | --- | --- |
| `grasp_spec` | `{"path":"app/cart.py","budget":100}` | Guidance for one edit in at most 100 words |
| `grasp_check` | `{}` | Findings including change rules when Git history is available |
| `grasp_explain` | `{"rule":"gateways"}` | The rule, its examples and findings |
| `grasp_test` | `{"rule":"gateways"}` | Fixture results for this rule |

The [GitHub action](github.md) writes a rich Markdown check summary (`$GITHUB_STEP_SUMMARY`) and
safe inline PR annotations (`::error` / `::warning`) with only `contents: read`, so it works on
private repositories and fork pull requests without GitHub Advanced Security. SARIF 2.1.0 upload
is optional (`sarif-file`). Use a published tag for both the action and the binary.

```yaml
- uses: GidiGumDrop/grasp@v0.9.0
  with:
    version: v0.9.0
    base: origin/main
    sarif-file: grasp.sarif
```

## grasp checks itself

grasp is developed under its own rules: [.grasp/](../.grasp) holds 26 rules covering pure extractors,
quiet library crates, determinism, function/file size, dead and duplicated code, regression tests,
and tests that may not be deleted, skipped or weakened. They check `crates/*.rs` directly (excluding
generated tables).

- After every edit an agent hook runs `target/release/grasp check --errors-only`.
- Before committing or finishing, [scripts/gate](../scripts/gate) must pass: `rustfmt`, `clippy`,
  `cargo test`, `target/release/grasp check`, `target/release/grasp test`, and the baseline growth
  check.
- [crates/core/tests/self_check.rs](../crates/core/tests/self_check.rs) plants a violation of every
  rule in grasp's own code and checks that grasp catches it.
