# Contributing a pack

A good pack is small, and right nearly every time. Its rules find mistakes that people and agents
really make with one library, that its linter does not find, and that are worth stopping a change for.

## Make it

Lay it out as [docs/packs.md](../docs/packs.md#what-a-pack-is) says, in `community/packs/NAME/`:

```
community/packs/django/
  grasp-pack.json
  README.md
  django.lp
  fixtures/django-no-sql-from-values/bad-f-string/shop/reports.py
  fixtures/django-no-sql-from-values/good-params/shop/reports.py
```

- **Names.** Every rule starts with `NAME-`, and every predicate you define with `NAME_`.
- **Facts.** `grasp facts` lists what a rule can ask about, `grasp facts --path FILE` shows what grasp
  sees in a file. Prefer `target` and `receiver`, which are resolved, to the bare name of a call.
- **Scope.** Give each rule `scope("NAME-rule", M) :- module(M, _, _).` or something else that is never
  empty. A rule whose scope is empty counts as broken, and the pack would fail a project that does not
  use the library yet.
- **Tests.** Join `file(P, code, _)` where tests, examples and generated code should be left out.
- **Severity.** `error` when it is always wrong, `warn` when there are good reasons for it.
- **Text.** `why` says what goes wrong, `fix` says what to write instead. Agents act on both, so they are
  about the code and nothing else.
- **Examples.** Code as it is in a real project, that you wrote or may publish under Apache-2.0. Each
  rule needs a `bad-` and a `good-` one. Add a `good-` one for each thing that looks similar and is fine.

## Try it

```bash
cargo build --release --bin grasp
target/release/grasp test -v --rules community/packs/NAME
target/release/grasp check PATH/TO/A/REAL/PROJECT --rules community/packs/NAME -v
```

Run it on at least two real projects that use the library, and read every finding. Whatever is wrong
becomes a `good-` example and a better rule. Add what you found to the table in
[README.md](README.md), with the commit. Say in the pack's README what it does not find.

## List it

Add the pack to [catalog.json](catalog.json), sorted by name. `version`, `summary` and `languages` are
those of the manifest. This prints the checksum, and shows that the pack can be installed:

```bash
target/release/grasp pack add ./community/packs/NAME --rules "$(mktemp -d)"
```

A pack in this repository has no `rev`: grasp takes it from the release it was built from. A pack in a
repository of your own is listed with `git`, `dir` if it is not at the root, and `rev`, the whole commit.

Then `cargo test -p grasp-core --test community` and `scripts/gate` have to pass.

## Change it

Raise `version` and update the catalog's `version` and `sha256`: a fix that finds less raises the last
number, a new rule the middle one, a renamed or removed rule the first. People turn rules off by name,
so a rule that goes away stops their update until they have removed that line.
