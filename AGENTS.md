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
crates/      Rust workspace: ir (the IR), syntax (shared tree-sitter helpers), python, rust,
             typescript and go (tree-sitter extractors), link (linker and facts, one linker per
             language), engine (rule engine), core (the grasp binary, server, init, lock, scip),
             tree-sitter-python (vendored grammar)
crates/core/tests/
             integration test suite; self_check.rs plants a violation of every .grasp rule
.grasp/      rules for this repository, with good/bad examples in .grasp/fixtures/<rule>/
examples/    rules for other codebases (Polar), with their own examples
scripts/     gate, hooks, and offline table generators (gen-codecs, gen-unicode)
FACTS.md     every fact a rule can read
docs/        schema.md (multi-language model, data flow, external facts, advice)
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
- **Heavy runs** (e.g., checking Polar) take 1.5 to 3 GB. Run them under a memory
  cap, one at a time: `systemd-run --user --scope -p MemoryMax=3500M -p MemorySwapMax=0 <command>`.
- **Integration tests** live under `crates/core/tests/` and cover extractors, linking, the rule
  engine, the CLI, schema facts, and grasp's own rules (`cargo test --workspace`).
