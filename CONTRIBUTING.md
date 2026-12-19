# Contributing to grasp

Thanks for your interest in contributing to grasp.

## Contributor License Agreement (CLA)

grasp is currently released under the **PolyForm Small Business License 1.0.0** (source-available),
with the option to offer commercial licenses or relicense under a permissive open-source license
such as MIT or Apache-2.0 in the future.

By submitting a pull request, patch, or other contribution to this repository, you agree that:

1. You own the rights to the contribution (or have permission to submit it under these terms).
2. You grant the copyright holder a perpetual, worldwide, non-exclusive, royalty-free, irrevocable
   license to use, modify, redistribute, and **relicense** your contribution under any license
   (including PolyForm Small Business, commercial licenses, MIT, or Apache-2.0).

If you do not want to grant these rights, please open an issue to discuss the change instead of
submitting a pull request.

## Local setup and checks

```bash
git config core.hooksPath .githooks
cargo build --release --bin grasp
cargo test --workspace
```

Before opening a pull request, make sure `scripts/gate` passes. It runs `rustfmt`, `clippy`,
`cargo test`, `target/release/grasp check`, `target/release/grasp test`, and baseline growth checks.

- Read a file's rules before editing: `target/release/grasp spec --path crates/link/src/lib.rs`
- Fix the code, not the rules. Do not add entries to `.grasp/baseline.lp`.
- New rules in `.grasp/` need at least one `good-*` and one `bad-*` fixture under
  `.grasp/fixtures/<rule>/` and a planted violation in `crates/core/tests/self_check.rs`.
