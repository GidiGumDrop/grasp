# Roadmap

See [releases](https://github.com/GidiGumDrop/grasp/releases) for published builds.

## Shipped milestones

| Release | What shipped and where it helps |
| --- | --- |
| 0.3 · Adoption | Preview with `grasp scan`, compact budgeted guidance (`--compact`, `--budget`), and `--base auto`. |
| 0.4 · Writing and sharing rules | Create tested rules with `grasp rule new`, test one rule with `grasp test --rule ID`, install pinned [community packs](packs.md), or adapt one of the [20 recipes](cookbook.md). |
| 0.5 · Review | Mine repeated corrections with `grasp learn --history`, jump to [editor diagnostics](guide.md#editor-diagnostics) (`--format gcc`), and experiment in the [playground](../playground/). |
| 0.6 · Claude Code plugin | First-class [Claude Code plugin](../plugin/) (`/grasp:setup`, `/grasp:rule`) plus the [directory variant](../plugin-directory/), keeping hooks scoped to the agent's own edits. |
| 0.7 · Bash & first-run precision | [Bash extractor and built-in pack](bash.md) (unread downloads, unquoted `rm -r`, `local x=$(cmd)` masking failures), plus cleaner first-run convention discovery. |
| 0.8 · Private-repo CI & JSX | Rich `$GITHUB_STEP_SUMMARY` reports and inline PR diff annotations in [action.yml](../action.yml) with only `contents: read` (no GHAS required); `base_branch` support and hooks that report only what the agent's branch broke, errors first; non-destructive JSON editing for `.claude/settings.json`; `grasp connect gitlab`; and TypeScript/JS JSX `element/3` + `attribute/3` facts. |
| Next · Broad agent & framework reach | `grasp connect` for Cursor, Codex, Copilot and `.mcp.json`; Homebrew tap and `@grasp-rules/cli` release automation; mainstream community packs (`nextjs`, `react`, `prisma`, `sqlalchemy`, `pytest`, `tokio`). |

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
- Add an optional `grasp lsp` server and Windows release target once core distribution channels settle.
