# Shell scripts

grasp reads scripts for `sh`, `bash`, `dash` and `ksh`, and Bats tests. A file is a script by its
extension (`.sh`, `.bash`, `.bats`), or without one by its first line: `#!/bin/bash`, or
`# shellcheck shell=bash` for one that is only sourced. Python and Node scripts are found by their
first line in the same way. A `.sh` file whose first line names another shell, such as zsh, is left
alone. Directories that start with a dot are not searched.

## What a script is in the facts

| In the script | Facts |
|---|---|
| the script `bin/deploy` | `module("bin/deploy", "bin/deploy", bash)`: its name is its path, extension included |
| `log() { .. }` in `lib/log.sh` | `def("lib/log.sh.log", function, ..)` |
| `rm -rf "$dir"` | `call`, and `target(At, "rm")`; `/usr/bin/rm` is `rm` too |
| `log hi`, with `lib/log.sh` sourced | `target(At, "lib/log.sh.log")` |
| `"$cmd" x` | `unresolved(At)` |
| `sudo rm x`, `xargs rm`, `find -exec rm`, `bash -c 'rm x'`, `trap 'rm x' EXIT` | a call of `rm` as well as one of what runs it |
| `as_root rm x`, with `as_root() { sudo "$@"; }` in the same script | a call of `as_root` and one of `rm` |
| `[[ .. ]]`, `(( .. ))`, `[ .. ]` | calls of `[[`, `((` and `[` |
| `rm -rf x` | `arg(At, 0, str("-rf"))`, `arg(At, "-r", none)`, `arg(At, "-f", none)`, `arg(At, 1, str("x"))` |
| `tool --to=x` | also `arg(At, "--to", str("x"))` |
| `A=1 tool`, `local A=1` | `arg(At, "A", str("1"))` |
| `rm $dir` | `unquoted(At, 0)` |
| `source "$(dirname "$0")/log.sh"` | `imports` of that script, if there is one |
| `local name=$1 mode=${2:-slow}` | `param(F, 0, "name")`, `param(F, 1, "mode")`, `optional(F, "mode")` |
| `$HOME`, where nothing sets it | `ref("env.HOME")` |
| `a \| b` | `chain(At_b, At_a)` |
| `cmd > out 2>&1` | `redirect(At, ">", str("out"))`, `redirect(At, "2>&", str("1"))` |
| `eval "$x"` / `source "$x"` | `dynamic(At, eval)` / `dynamic(At, dynamic_import)` |
| `curl -X POST "$host/users/$id"` | `request(At, post, "/users/{}")` |
| `@test "adds" { .. }`, `test_*` in a test file | `test`, with `asserts` and `skipped` |

`grasp facts --path FILE` shows all of them for a script of yours.

## When a command fails

`discarded(At)` says that nothing sees whether the command failed. That depends on where it stands:

- Under `set -e` a plain command is seen. Without it, one is not, unless `||`, `if` or the like asks.
- `local x=$(cmd)` hides that `cmd` failed, `set -e` or not. So does `echo "$(cmd)"`.
- In `a | b` nothing sees `a` fail, unless `pipefail` is set.
- How a function or script ends is how its last command does, and its caller sees that.

`catches(F, "any", At, How)` is what a `||` or an `if !` does about it: `cmd || true` `swallows` it, or
is `explained` if a comment says why; `cmd || exit 1` `reraises` it; anything else `handles` it.

## The `bash` pack

`grasp init` installs it where there are shell scripts.

| Rule | What it finds |
|---|---|
| `no-remote-scripts` | `curl .. \| sh`, `bash -c "$(curl ..)"` |
| `quoted-rm` | `rm -r $dir` without quotes |
| `no-lost-failures` | `local x=$(mktemp)`, and the same with a function that means to end the script by `exit` |

The `tests`, `cleanup` and `size` packs work on scripts as on other code, and `security` finds
`curl -k`. They do not repeat what [ShellCheck](https://www.shellcheck.net) already tells about any
script: grasp is for the rules of your project.

## A rule of your own

Say every package goes through `lib/pkg.sh`:

```prolog
rule("packages", error).
title("packages", "Packages are installed and removed by lib/pkg.sh").
why("packages", "It asks once, writes down what was there, and works offline.").
fix("packages", "Source lib/pkg.sh and call pkg_add or pkg_drop.").
applies("packages", "*.sh").

scope("packages", M) :- module(M, _, bash), M != "lib/pkg.sh".
violation("packages", O, at(P,L,N)) :-
    target(at(P,L,N), ("pacman";"yay")), call(at(P,L,N), O, _, _), P != "lib/pkg.sh".
```

`grasp rule new --lang bash --template restricted-call --target pacman --allow lib/pkg.sh` writes a rule
like it, with examples. `applies("packages", "*.sh")` also shows the rule to an agent that is about
to edit `bin/deploy`, a script without an extension.

## Limits

- Scripts are read as they are written. What `eval` or `alias` makes of them, and functions that are
  defined under a name put together at run time, are not seen.
- A variable has every value it is given anywhere in the function or script.
- `source` is followed when the path can be told from the script: from the top of the repository, next to
  the script, or by way of `$0`, `BASH_SOURCE`, `dirname`, `cd .. && pwd` and `git rev-parse`.
- A function that runs the command it is given is known as one in the script that defines it, not in
  those that source it.
- zsh and fish are not read.
