## Summary

<!-- What changed and why? Link any related issues. -->

## Type of change

- [ ] Bug fix
- [ ] New or updated rule / pack
- [ ] Extractor, linker, engine, or fact schema change
- [ ] Documentation or contributor tooling

## Verification

- [ ] `scripts/gate` passes locally (`rustfmt`, `clippy`, `cargo test`, `grasp check`, `grasp test`, and baseline check).
- [ ] For rule or pack changes: added `good-*` and `bad-*` fixtures under `fixtures/<rule>/` (and a planted violation in `crates/core/tests/self_check.rs` if editing `.grasp/`).
- [ ] For built-in pack changes: checked precision on at least one real repository and reviewed findings.
- [ ] For fact or schema changes: updated `FACTS.md` (and `docs/schema.md` if applicable) and added tests in `crates/core/tests/`.
- [ ] No unapproved additions to `.grasp/baseline.lp`.

## Notes for reviewers

<!-- If you changed an existing `.grasp/` rule, explain why and point to the fixture showing the case. -->
