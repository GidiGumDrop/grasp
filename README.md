<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/wordmark-dark.svg">
    <img src="docs/brand/wordmark.svg" alt="grasp" width="280">
  </picture>
</h1>

<p align="center">
  <strong>grasp finds the conventions your code already follows and writes them as tested rules.<br>
  Your coding agent reads them before an edit, and your CI checks them after it.</strong>
</p>

<p align="center">It runs locally and needs no model or account.</p>

<p align="center">
  <a href="https://github.com/GidiGumDrop/grasp/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/GidiGumDrop/grasp/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/GidiGumDrop/grasp/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/GidiGumDrop/grasp?label=release&amp;color=0026c3"></a>
  <a href="plugin/"><img alt="Claude Code plugin" src="https://img.shields.io/badge/Claude%20Code-plugin-D97757?logo=claude&amp;logoColor=white"></a>
  <a href="LICENSE"><img alt="License Apache 2.0" src="https://img.shields.io/badge/License-Apache%202.0-4d7dff"></a>
</p>

<p align="center">
  <a href="docs/schema.md"><img alt="Python" src="https://img.shields.io/badge/Python-3776AB?logo=python&amp;logoColor=white"></a>
  <a href="docs/schema.md"><img alt="TypeScript" src="https://img.shields.io/badge/TypeScript-3178C6?logo=typescript&amp;logoColor=white"></a>
  <a href="docs/schema.md"><img alt="JavaScript" src="https://img.shields.io/badge/JavaScript-B59B00?logo=javascript&amp;logoColor=white"></a>
  <a href="docs/schema.md"><img alt="Rust" src="https://img.shields.io/badge/Rust-A72145?logo=rust&amp;logoColor=white"></a>
  <a href="docs/schema.md"><img alt="Go" src="https://img.shields.io/badge/Go-00799C?logo=go&amp;logoColor=white"></a>
  <a href="docs/bash.md"><img alt="Bash" src="https://img.shields.io/badge/Bash-3F8F29?logo=gnubash&amp;logoColor=white"></a>
</p>

<p align="center">
  <a href="#try-it-in-a-repository">Try it</a> ·
  <a href="docs/guide.md">Guide</a> ·
  <a href="docs/authoring.md">Write a rule</a> ·
  <a href="docs/cookbook.md">Recipes</a> ·
  <a href="playground/">Playground</a> ·
  <a href="docs/evidence.md">Measurements</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

<p align="center">
  <a href="docs/demo/grasp.mp4"><img src="docs/demo/preview.gif" width="820" alt="30-second demo. Three modules use one Redis client. An agent imports Redis directly, grasp flags the line, and the corrected import passes."></a>
</p>

<p align="center">
  <a href="docs/demo/grasp.mp4">Watch in 1080p with sound</a> · <a href="docs/demo/">Reproduce the example</a>
</p>

## <img src="docs/brand/icons/rule.svg" width="22" alt="">&nbsp;What a rule looks like

In the demo, three modules use Redis through `app.redis_store`, and only that module imports `redis`.
From that, `grasp init` writes this rule to `.grasp/learned.lp`:

```prolog
gateway("redis", "app.redis_store").  % 3 other modules go through it

rule("gateways", error).
title("gateways", "A package with a part of its own is used only through that part").
why("gateways", "Used from several places, the package's errors, settings and upgrades have to be dealt with in all of them.").
fix("gateways", "Here, import redis only in app.redis_store. Call the part that wraps the package, and add there what is missing.").
applies("gateways", "*").

scope("gateways", M) :- app(M, _).
wraps(M, Pkg) :- gateway(Pkg, A), within(M, A).
violation("gateways", (M, Pkg), at(P,L,K)) :-
    gateway(Pkg, _), imports_package(M, Pkg, at(P,L,K)), app(M, P), not wraps(M, Pkg).
```

Your agent reads the `title`, `why` and `fix`. The last statement is the check. Read `:-` as "if" and a comma as "and":
it is a violation if module `M` imports a package that has a gateway, `M` is application code, and `M` is not
part of that gateway. If the agent still adds `import redis` to `app/cart.py`, `grasp check` fails:

```text
error[gateways]: A package with a part of its own is used only through that part
  app/cart.py:1  import redis
  fix: Here, import redis only in app.redis_store. Call the part that wraps the package, and add there what is missing.
```

## <img src="docs/brand/icons/terminal.svg" width="22" alt="">&nbsp;Try it in a repository

On Linux or macOS, install the latest release to `~/.local/bin`. There is no Windows build.

```sh
curl -fsSL https://raw.githubusercontent.com/GidiGumDrop/grasp/main/install.sh | sh
cd /path/to/your/project
grasp scan
```

`scan` previews the rules, shows what they find and replays recent commits. It leaves your working tree alone.

You can also [download a release](https://github.com/GidiGumDrop/grasp/releases) or build a checkout with
`cargo install --locked --path crates/core`. Don't install by name from a registry: `grasp`, `grasp-core` and
`grasp-cli` on crates.io and `grasp` on npm are other projects.

## <img src="docs/brand/icons/keep.svg" width="22" alt="">&nbsp;Keep the rules you want

```sh
grasp init                         # create .grasp/ and baseline existing findings
grasp rules                        # review what will run
grasp spec --path app/cart.py      # see the guidance an agent gets
grasp check --base auto            # include changes such as a deleted test
```

Review the generated files before committing them. Edit any rule, or disable one with `off("rule-id").`
in `.grasp/settings.lp`. Then `grasp connect claude git github` checks edits in Claude Code, commits and pull
requests, `grasp connect gitlab` prints a job for merge requests, and `grasp connect agents` tells other
agents about the rules. [How each one works](docs/guide.md#agents-git-and-ci).

The [Claude Code plugin](plugin/) sets this up from inside a session:

```
/plugin install grasp --marketplace GidiGumDrop/grasp
/grasp:setup
```

To write your own, run `grasp rule new` or see the [authoring guide](docs/authoring.md), [20 recipes](docs/cookbook.md),
[playground](playground/), [community packs](docs/packs.md), [rules from Git history](docs/learning.md),
[how shell scripts are read](docs/bash.md) and [fact reference](FACTS.md).

## <img src="docs/brand/icons/compare.svg" width="22" alt="">&nbsp;How is this different?

grasp writes the first rules for you, and a rule can follow imports and calls from file to file.
Often another tool is the better choice:

- **An ordinary linter**, such as Ruff or ESLint, for common mistakes and style. It has many ready-made
  rules and can fix some problems itself. grasp does not replace it.
- **Semgrep or ast-grep**, when a pattern that looks like the code can describe what you want to find. Both cover
  more languages and can apply fixes, and Semgrep has a public registry of ready-made rules.
- **An architecture linter**, such as import-linter for Python, when your rules are only about imports.
  It can state the Redis rule above in a few lines of configuration.
- **A plain `AGENTS.md`**, when a sentence is enough or the rule needs judgment. There is nothing
  to install, but the file itself checks nothing.

## <img src="docs/brand/icons/limits.svg" width="22" alt="">&nbsp;What can it miss?

A rule can check that an authentication call is reachable without knowing whether it rejects
the right requests. Counting assertions can miss a changed expected value. Review generated
rules and inspect their examples before relying on them. For checks an agent must not be able to change,
protect the rules, baseline and checker in CI. See the [measurements and limitations](docs/evidence.md).

## <img src="docs/brand/icons/contribute.svg" width="22" alt="">&nbsp;Contribute

A useful first contribution is a small example where a rule gets the answer wrong:
[report a finding](https://github.com/GidiGumDrop/grasp/issues/new/choose). The [tutorial](docs/first-contribution.md),
[roadmap](docs/roadmap.md) and [contributor guide](CONTRIBUTING.md) help with code. Ask questions in
[Discussions](https://github.com/GidiGumDrop/grasp/discussions) and report vulnerabilities [privately](SECURITY.md).

<p align="center">
  <a href="LICENSE">Apache 2.0</a> · <a href="NOTICE">Notices</a><br><br>
  <a href="https://www.tensorblock.co/mcp/servers/github-gidigumdrop-grasp-5aea3a9e"><img alt="Indexed on TensorBlock MCP Index" src="https://mcp-index.tensorblock.co/v1/servers/github-gidigumdrop-grasp-5aea3a9e/badge.svg"></a>
  <a href="https://m8ven.ai/mcp/gidigumdrop-grasp-9fyx2g?s=readme"><img alt="M8ven Score" src="https://m8ven.ai/badge/mcp/gidigumdrop-grasp-9fyx2g?v=aac7c0e152866d3e4d42c496548904af"></a>
</p>
