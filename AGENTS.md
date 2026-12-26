# grasp

grasp replaces skill files with `.lp` rules that are both what an agent reads and the check it has
to pass. Scope: rules about code and changes to code. This file holds orientation and procedures only.

## The code rules are not here

This repository's code rules live in [.grasp/](.grasp), and grasp enforces them on its own code.

- Before editing a file, read its rules: `target/release/grasp spec --path crates/link/src/lib.rs`
- After every edit, a hook runs `grasp check` and shows you any error.
- Before you finish, `scripts/gate` must pass. A Stop hook enforces it, and git's pre-commit hook runs it too.

Fix the code, never the rules. Never add entries to `.grasp/baseline.lp`: the gate rejects that and a
human must approve it. If a rule is wrong, change it in the open with a good or bad example that
shows the case, and say so when you finish.

## Layout

```
crates/      Rust workspace: bytes (compact encoding), ir (the IR), syntax (what the
             parsers share), python, rust, typescript, go and bash (source to IR), link (linker and
             facts, one linker per language), engine (rule engine, and splitting rules into a part
             per file and the rest), core (the grasp binary, server, init, lock, scip)
crates/core/src/pipeline/
             one check: parse, link, run the per-file part of the rules, save for the next check
crates/core/src/learn/
             what `grasp init` learns: questions to the code (ask.lp) and the rules it writes;
             history/ is `grasp learn --history`, rules from what commits kept correcting
crates/core/src/author/
             `grasp rule new`: templates, the questions it asks, the examples it writes
crates/core/src/external_packs/
             `grasp pack`: rules from elsewhere, pinned in .grasp/packs.lock.json
crates/core/packs/
             the packs `grasp init` installs, each with good/bad examples in fixtures/<rule>/
crates/core/tests/
             integration test suite; self_check.rs plants a violation of every .grasp rule
community/   packs for one library each, listed in catalog.json; not checked by .grasp
playground/  a local page to try rules in
plugin/      the Claude Code plugin: hooks, /grasp:setup and /grasp:rule; listed in .claude-plugin/.
             Raise `version` in its plugin.json with every change, or nobody gets the update
plugin-directory/
             the same without hooks or scripts, for Anthropic's plugin directory, which lists those only
             for verified organizations. Named grasp-code-rules there, as "grasp" is taken. Change the
             skills of both together, and do not write `eval`: the directory takes it for a shell command.
             It may not change settings either, so it does not mention `grasp connect`
.grasp/      rules for this repository, with good/bad examples in .grasp/fixtures/<rule>/
scripts/     gate, hooks, and offline table generators (gen-codecs, gen-unicode)
FACTS.md     every fact a rule can read
docs/        schema.md (multi-language model, data flow, external facts, advice),
             authoring.md (writing rules: templates, questions to the code, traces),
             bash.md (how shell scripts are read), packs.md (grasp pack), learning.md (rules from history), guide.md (configuration)
```

## Setup

```
cargo build --release --bin grasp
git config core.hooksPath .githooks      # runs scripts/gate before each commit
```

Building needs a Rust toolchain (edition 2024). After changing `crates/`, rebuild with
`cargo build --release --bin grasp`; `scripts/gate` does this when the build is out of date.

## Procedures

- **Adding a rule** to `.grasp/`: the rule, at least one `good-*` and one `bad-*` example in
  `.grasp/fixtures/<rule>/`, and a planted violation in `crates/core/tests/self_check.rs`.
  `grasp test` must pass.
- **A rule needs something grasp cannot see**: add the fact to grasp itself (`crates/link/src/emit.rs`,
  `FACTS.md`, a test), never a workaround in the rule. That is how grasp learns from being used on itself.
- **Changing a pack** in `crates/core/packs/`: examples as above, then run `grasp init --rules DIR` on
  real repositories and read what it finds. A default rule that is often wrong costs more than it
  is worth.
- **Heavy runs** (e.g., checking Polar) take 1.5 to 3 GB. Run them under a memory
  cap, one at a time: `systemd-run --user --scope -p MemoryMax=3500M -p MemorySwapMax=0 <command>`.
- **Integration tests** live under `crates/core/tests/` and cover extractors, linking, the rule
  engine, the CLI, schema facts, and grasp's own rules (`cargo test --workspace`).
