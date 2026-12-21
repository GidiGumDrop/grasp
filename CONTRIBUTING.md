# Contributing to grasp

Thanks for your interest in contributing to grasp.

## License

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
grasp shall be licensed under the [Apache License, Version 2.0](LICENSE) (per Section 5 of the
license), without any additional terms or conditions.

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
