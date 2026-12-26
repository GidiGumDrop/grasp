# Contributing to grasp

A small example is enough to start. If grasp flags valid code or misses a bug, use the
[playground](playground/) to reduce the case and export a pair of fixtures. Remove private
details before attaching anything to an issue.

| What you know | A useful first change |
| --- | --- |
| One failing example | Add a fixture or [report a mismatch](https://github.com/GidiGumDrop/grasp/issues/new/choose) |
| A framework | Write a [community pack](docs/packs.md) and test it in a project you maintain |
| A language | Compare `grasp facts --path FILE` with [the schema](FACTS.md) and add an extractor test |
| Rust | Start with a [focused project](docs/roadmap.md) and a failing integration test |

New to the repository? Start with the [5-minute first contribution tutorial](docs/first-contribution.md)
or browse 20 tested rule patterns in the [Rule Cookbook](docs/cookbook.md).

## Repository layout

```text
crates/              Rust workspace (edition 2024):
  bytes, ir, syntax  compact encoding, shared IR, and parser helpers
  python, rust,
  typescript, go,
  bash               per-language extractors (source -> IR)
  link               per-language incremental linkers and fact emission
  engine             stratified rule engine and per-file/cross-file splitter
  core               CLI, server, init/learn, packs, MCP, OSV, SCIP
crates/core/packs/   built-in rule packs installed by `grasp init`, with fixtures/
community/           packs for one library each, installed by `grasp pack add`
playground/          local page for trying rules
crates/core/tests/   integration tests (extractors, linker, engine, CLI, self_check.rs)
.grasp/              grasp's own rules and fixtures (enforced on `crates/*.rs`)
scripts/             gate, hooks, and offline table generators
FACTS.md             full fact schema reference
docs/                guide.md, authoring.md, cookbook.md, packs.md, learning.md, schema.md,
                     bash.md
```

## Local setup

Requires a Rust toolchain supporting edition 2024.

```bash
git config core.hooksPath .githooks     # runs scripts/gate before every commit
cargo build --release --bin grasp
cargo test --workspace
```

After changing any code under `crates/`, rebuild with `cargo build --release --bin grasp` (or let
`scripts/gate` rebuild it automatically when out of date).

## Day-to-day workflow

grasp enforces its own code rules in [.grasp/](.grasp) against `crates/*.rs`:

- **Before editing a file**, read the rules that apply to it:
  ```bash
  target/release/grasp spec --path crates/link/src/lib.rs
  ```
- **Inspect what grasp extracts from any file**:
  ```bash
  target/release/grasp facts --path path/to/file.rs
  ```
- **Before opening a pull request**, run the full gate:
  ```bash
  scripts/gate
  ```
  `scripts/gate` runs `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace`, `target/release/grasp check --no-server --no-cache --base <merge-base> --facts .grasp/vulns.jsonl`,
  `target/release/grasp test`, and checks that no entries were added to `.grasp/baseline.lp`.

**Fix the code, not the rules.** Never add entries to `.grasp/baseline.lp` — the gate rejects
baseline additions unless explicitly approved by a maintainer. If a rule itself is wrong, update the
rule in the open with a `good-*` or `bad-*` fixture demonstrating the case and explain why in your PR.

## Ways to contribute

### 1. Add or improve a built-in rule pack (`crates/core/packs/`)

Packs live in `crates/core/packs/<pack>/` and share helpers from `crates/core/packs/base/_code.lp`.

- Add or update the rule in `crates/core/packs/<pack>/<pack>.lp`.
- Add at least one `good-*` and one `bad-*` example under `crates/core/packs/<pack>/fixtures/<rule>/`.
  - Differential (`--base`) rules use `base/` and `head/` subdirectories inside each case.
  - External-fact rules include a `facts.jsonl` file inside each case.
- If creating a new pack, register it in `crates/core/src/packs.rs`.
- Test precision on at least one real repository (`grasp init --rules DIR` or `grasp check --rules DIR`)
  and review every finding. Default rules that fire false alarms cost more than they are worth.

### 2. Add a self-check rule (`.grasp/`)

- Add the rule to the appropriate `.grasp/*.lp` file.
- Add at least one `good-*` and one `bad-*` example under `.grasp/fixtures/<rule>/`.
- Add a planted violation in `crates/core/tests/self_check.rs` proving grasp catches it on its own
  codebase.
- Verify `target/release/grasp test` and `scripts/gate` pass.

### 3. Add a fact or fix extraction / linking

If a rule needs information grasp cannot see, add the fact to grasp rather than working around it in
a rule:

- Emit the fact in `crates/link/src/emit.rs` (and update extractor crates / `crates/ir` if needed).
- Document it in [FACTS.md](FACTS.md) (and [docs/schema.md](docs/schema.md) if it adds a new concept).
- Add integration tests under `crates/core/tests/`.
- Respect grasp's architectural invariants in `.grasp/` (`ir-is-pure`, `no-io-in-engine`,
  `no-layer-inversion-engine`, `no-cross-extractor-imports`, `no-hash-order`, `no-unwrap-in-lib`,
  `library-is-quiet`).

### 4. Report bugs, false alarms, or language requests

Use the [GitHub issue forms](.github/ISSUE_TEMPLATE/) for false positives, false negatives,
pack/rule requests, and language support. Including a minimal snippet and `grasp facts --path <file>`
output is the fastest way to get a fix landed.

## Pull request checklist

- [ ] `scripts/gate` passes cleanly.
- [ ] New or changed rules include `good-*` and `bad-*` fixtures (`grasp test` passes).
- [ ] Self-check rules in `.grasp/` include a planted violation in `crates/core/tests/self_check.rs`.
- [ ] Schema/fact changes update [FACTS.md](FACTS.md) and include tests in `crates/core/tests/`.
- [ ] No unapproved additions to `.grasp/baseline.lp`.

## License

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
grasp shall be licensed under the [Apache License, Version 2.0](LICENSE) (per Section 5 of the
license), without any additional terms or conditions.
