# Roadmap

The milestones describe the scope of this branch. See [releases](https://github.com/GidiGumDrop/grasp/releases) for published builds.

| Milestone | What to try |
| --- | --- |
| 0.3 · Adoption | Preview with `grasp scan`, inspect compact guidance, and compare against an automatic Git base. |
| 0.4 · Writing and sharing rules | Create a rule, test it in isolation, install a community pack, or adapt one of the [20 recipes](cookbook.md). |
| 0.5 · Review | Look for repeated corrections in Git history, inspect PR findings, jump to [editor diagnostics](guide.md#editor-diagnostics) and experiment in the [playground](../playground/). |

## Good first contributions

Each task has a way to tell when it is done. Start with the [walkthrough](first-contribution.md)
and check [open issues](https://github.com/GidiGumDrop/grasp/issues) before working on larger changes.

- **Improve a diagnosis.** Find a message in [the built-in packs](../crates/core/packs/)
  that leaves the repair unclear. Show the old and proposed output on a real example.
- **Add a fixture.** Pick an uncovered alias or import style in a framework you know.
  Add the smallest passing and failing example you can, and show the result of `grasp test --rule ID`.
- **Try a community pack on a new project.** Record the commit and enabled rules,
  review each finding and share anonymized false positives. Leave proprietary code out.
- **Exercise the playground.** Use only a keyboard to edit a rule, jump to a finding,
  switch the expected result and download the fixtures. Report any inaccessible control.
- **Check a learned convention.** Try [the Redis example](demo/) with two wrappers.
  Test that a package used in unrelated modules is left alone. The learner lives in
  [crates/core/src/learn](../crates/core/src/learn/).

## Larger problems

- Distinguish a changed test expectation from a weaker assertion without flagging ordinary refactors.
- Improve name resolution through untyped helpers. Start with one small reproducible case
  and document what should remain unknown.
- Publish a repeatable evaluation of learned rules on held-out commits, with false positives
  counted separately from genuine regressions.
