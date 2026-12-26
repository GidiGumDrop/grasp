<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/brand/wordmark-dark.svg">
  <img src="docs/brand/wordmark.svg" alt="grasp" width="220">
</picture>

**Teach your coding agent the rules of your repository. Check every change against them.**

grasp learns conventions from existing code and saves them as readable, tested rules.
The same rule tells an agent what to do before an edit and tells CI whether the edit passed.
It runs locally on Python, Rust, TypeScript, JavaScript, Go and Bash.

[![CI](https://github.com/GidiGumDrop/grasp/actions/workflows/ci.yml/badge.svg)](https://github.com/GidiGumDrop/grasp/actions/workflows/ci.yml)
[![Indexed on TensorBlock MCP Index](https://mcp-index.tensorblock.co/v1/servers/github-gidigumdrop-grasp-5aea3a9e/badge.svg)](https://www.tensorblock.co/mcp/servers/github-gidigumdrop-grasp-5aea3a9e)

[![30-second demo. Three modules use one Redis client. An agent imports Redis directly, grasp flags the line, and the corrected import passes.](docs/demo/preview.gif)](docs/demo/grasp.mp4)

[Watch in 1080p with sound](docs/demo/grasp.mp4) · [Reproduce the example](docs/demo/) · [Read the guide](docs/guide.md)

## Try it in a repository

On Linux or macOS, install the latest release to `~/.local/bin`.

```sh
curl -fsSL https://raw.githubusercontent.com/GidiGumDrop/grasp/main/install.sh | sh
cd /path/to/your/project
grasp scan
```

You can read the [installer](install.sh) first, [download a release](https://github.com/GidiGumDrop/grasp/releases) yourself,
or build a checkout with `cargo install --locked --path crates/core`.

`scan` previews rules, shows findings and replays recent commits. It leaves your working tree
alone. For example, when all Redis access goes through one module, grasp can learn this rule.

```text
Learned from this code, which already does it
  gateways      redis only in app.redis_store
```

## Keep the rules you want

```sh
grasp init                         # create .grasp/ and baseline existing findings
grasp rules                        # review what will run
grasp spec --path app/cart.py      # see the guidance an agent gets
grasp check --base auto            # include changes such as a deleted test
```

Review the generated files before committing them. You can edit any rule, add examples,
or disable one with `off("rule-id").` in `.grasp/settings.lp`. Use `advice` for judgment
calls that should stay visible to agents without blocking a change.

In Claude Code, the [plugin](plugin/) does the rest of this from inside a session. It also turns a
convention into a rule when you type `/grasp:rule` and describe it.

```
/plugin install grasp --marketplace GidiGumDrop/grasp
/grasp:setup
```

Choose where to run checks with `grasp connect`. Each target is optional.

| Command | What it adds |
| --- | --- |
| `grasp connect agents` | Instructions for agents that read `AGENTS.md` |
| `grasp connect claude` | Claude Code edit and stop hooks |
| `grasp connect git` | A pre-commit check or instructions for an existing hook |
| `grasp connect github` | A [pull request check](docs/github.md) with annotations and a summary |

Agents can also use `grasp mcp`. To limit the context for one edit, run
`grasp spec --path app/cart.py --budget 100`. This limits the guidance to 100 words.
Every enabled check still runs.

## Write a rule

Start with `grasp rule new` or experiment in the [local playground](playground/).
Edit a snippet and a rule side by side, inspect the facts, then export a passing and a failing example.

```sh
grasp facts --path app/cart.py
grasp explain gateways
grasp test --rule gateways
```

The last two commands apply to the [demo project](docs/demo/). Substitute any ID from `grasp rules`.

- [Authoring guide](docs/authoring.md) and [20 recipes](docs/cookbook.md)
- [Community packs](docs/packs.md) and [learning from Git history](docs/learning.md)
- [Fact reference](FACTS.md), [language model](docs/schema.md) and [shell scripts](docs/bash.md)
- [Configuration, baselines, caching and external facts](docs/guide.md)

## What can it miss?

A rule can check that an authentication call is reachable without knowing whether it rejects
the right requests. Counting assertions can miss a changed expected value. Review generated
rules and inspect their examples before relying on them. For checks an agent must not be able to change,
protect the rules, baseline and checker in CI. See the [measurements and limitations](docs/evidence.md).

## Contribute

A useful first contribution is a small example where a rule gets the answer wrong.
[Report a finding](https://github.com/GidiGumDrop/grasp/issues/new/choose), follow the
[first contribution tutorial](docs/first-contribution.md), or pick a task from the
[roadmap](docs/roadmap.md). The [contributor guide](CONTRIBUTING.md) covers setup and tests.
Ask questions in [Discussions](https://github.com/GidiGumDrop/grasp/discussions) and report
vulnerabilities [privately](SECURITY.md).

[Apache 2.0](LICENSE) · [Notices](NOTICE)
