# grasp for Claude Code

Claude reads your CLAUDE.md, agrees with it, and sometimes ignores it anyway. With this plugin, your project's
conventions are rules that Claude reads before an edit and has to pass after it.

```
/plugin install grasp --marketplace GidiGumDrop/grasp
/grasp:setup
```

`/grasp:setup` installs grasp if you agree, shows the conventions it learned from your code, and creates the rules
you want. It works on Python, TypeScript, JavaScript, Rust and Go, on Linux and macOS.

## What you get

- **A check after every edit.** If Claude breaks a rule, it sees the exact line and the reason, and fixes it while it
  is still working on the file. It is not interrupted for what your main branch breaks already.
- **A check before Claude finishes.** It is sent back once to fix what is left. If it cannot, you are told.
- **`/grasp:rule`** turns a convention into a rule. For example, `/grasp:rule only app/cache.py may import redis`.
- **A baseline that Claude cannot edit.** Its edit tools are refused on `.grasp/baseline.lp`, where accepted findings
  are kept. This does not cover shell commands, so for a check that nobody can get around, run grasp
  [in CI](https://github.com/GidiGumDrop/grasp/blob/main/docs/github.md) as well.

grasp checks structure, not meaning. It can see that an endpoint calls the authentication function, not that the
function is right. Review the rules before you rely on them.

Claude asks before it runs a command that is new to it. To let it read your rules without asking, allow `Bash(grasp spec *)`
in `/permissions`.

## What it runs

The plugin is a few short shell scripts and two skills. In a project without a `.grasp/` directory, the hooks do nothing.

| When | What runs |
| --- | --- |
| A session starts | A script tells Claude that the project has rules, or that grasp is missing |
| Before an edit | A script refuses edits to `.grasp/baseline.lp` |
| After an edit | `grasp hook edit` |
| Before Claude finishes | `grasp hook stop` |

The checks run on your computer and send nothing anywhere. The plugin does not contain or download the `grasp` program.
It needs grasp 0.6.0 or later.
`/grasp:setup` asks you before it runs the
[installer](https://github.com/GidiGumDrop/grasp/blob/main/install.sh), which downloads a release from GitHub and
checks its checksum. You can also [install it yourself](https://github.com/GidiGumDrop/grasp#try-it-in-a-repository).

If you ran `grasp connect claude` in a project, the checks are set up there already and the plugin leaves them to it.

[Documentation](https://github.com/GidiGumDrop/grasp) · [Report a wrong finding](https://github.com/GidiGumDrop/grasp/issues/new/choose) ·
Apache 2.0
