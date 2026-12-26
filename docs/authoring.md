# Writing rules

A rule is a few lines in a `.lp` file in `.grasp/`, with code that breaks it and code that keeps it in
`.grasp/fixtures/<rule>/`. Three commands help to get there:

| Command | What it is for |
|---|---|
| `grasp rule new` | write a rule and its examples from a template |
| `grasp query 'BODY'` | see what the body of a rule matches in your code, before there is a rule |
| `grasp explain RULE --trace` | see which facts a finding follows from, or where a rule stops matching |

[FACTS.md](../FACTS.md) lists every fact a rule can read; `grasp facts NAME` shows one of them.

## Start from a template

At a terminal, `grasp rule new` asks what it needs to know, shows the rule and asks before it writes. An
option answers a question in advance. A script gives all of them, and is told what is missing:

```
grasp rule new --template restricted-call --target os.system --allow app.shell \
  --why "Commands started all over the code cannot be secured in one place."
```

| Template | What it holds | Needs |
|---|---|---|
| `restricted-call` | only some modules call these functions, or none does | `--target` |
| `restricted-import` | only some modules import these packages or modules, or none does | `--target` |
| `naming` | names of one kind end in a certain word | `--kind`, `--ends-with`, and `--within` or `--inherits` |
| `required-decorator` | definitions of one kind carry a decorator or attribute | `--kind`, `--target`, and `--within` or `--inherits` |

Every template needs `--why`: agents read it with the rule, and only you know it. `--lang` is needed when
the codebase has more than one language. `--id`, `--title`, `--fix`, `--severity` and `--applies` have
defaults. More examples:

```
grasp rule new --template restricted-import --target redis --allow app.cache --why "..."
grasp rule new --template naming --kind class --inherits app.db.Repository --ends-with Repository --why "..."
grasp rule new --template required-decorator --kind function --within app.api \
  --target app.auth.login --why "..."
```

- `--target`, `--allow`, `--within`, `--ends-with` and `--applies` can be repeated.
- `--allow` and `--within` name modules, and cover what is inside them.
- `--inherits` in Python and TypeScript also finds what inherits indirectly. In Rust it is a trait that
  the type implements.
- Names that start with an underscore are left out by `naming` and `required-decorator`.
- `--dry-run` prints the rule and its examples and writes nothing.

**What you get is tested.** grasp writes one good and one bad example, and writes the rule only if it
passes the one and flags the other, and has something to look at in your code. Otherwise nothing is
written. It then says what the rule finds today, and notes names that your code does not have: a
misspelt function is a rule that never finds anything.

**Names are the ones in the facts**, not always the ones in the code. To see what grasp calls something,
look at a file that uses it: `grasp facts --path app/web.py target`. For example, `eval` in Python is
`builtins.eval`, `axios.get` with a default import is `axios.axios.get`, and `Command::new` in Rust is
`std.process.Command.new`.

For shell scripts, `--target` is a command, such as `pacman`, or a function of a script,
`lib/log.sh.say`. See [shell scripts](bash.md).

Limits: the facts do not have decorators for TypeScript and Bash, nor what a Go type implements. Calls that grasp
cannot resolve, such as a bare `fetch()` in TypeScript or a method on a value of unknown type, have no
name to restrict. A function that is passed on instead of called is not a call.

## Ask the code

A question is the body of a rule. The answer is what its variables can be:

```
$ grasp query 'call(At, F, _, "system"), def(F, K, _, _)'
At              F                   K
app/shell.py:5  "app.shell.run"     function
app/web.py:10   "app.web.Users.go"  method
2 answers
```

Places are shown as `path:line`; everything else is written as a rule would have it. Variables that
start with `_` are not shown. When nothing matches, the answer says how far the question got:

```
$ grasp query 'def(F, function, M, _), lines(M, N), N > 100'
Nothing matches
  def(F,function,M,_)  5 matches
  lines(M,N)           5 matches
  N > 100              nothing
```

- What your rules conclude can be asked for as well: `grasp query 'shell_exempt(M)'`.
- `--path FILE` keeps the answers with a place in that file, `--limit N` shows more than 50, and
  `--json` is for scripts.
- `--base REV` lets a question use `was(..)`, and `--facts FILE` or `--scip FILE` facts from elsewhere.

`grasp query` without a question reads one from each line. A line with `:-` defines something for the
lines after it, and `facts NAME` explains a fact:

```
big(M) :- lines(M, N), N > 400.
big(M), not segment(M, "tests")
```

At a terminal a mistake is reported and you go on. From a pipe the first one ends it with exit code 2.
Whether there are answers does not change the exit code: that is what `grasp check` is for.

## Find out why

`grasp explain RULE --trace` shows each finding with the statements and facts it follows from. What
something follows from is indented below it:

```
app/web.py:10  os.system("ls")
  violation("shell",("app.web.Users.go","os.system"),at("app/web.py",10,2))  [shell.lp:22]
    shell_call("os.system",at("app/web.py",10,2))  [shell.lp:15]
      target(at("app/web.py",10,2),"os.system")  [in the code]
      shell_target("os.system")  [shell.lp:10]
    ...
    shell_checked("app.web")  [shell.lp:13]
      module("app.web","app/web.py",python)  [in the code]
      not shell_exempt("app.web")  [there is none]
```

There can be several ways to the same finding; this is one of those with the fewest steps. It includes
findings that the baseline accepts. `--path FILE` and `--limit N` choose which are shown. If the rule
finds nothing, you see for each of its `violation` statements where it stops matching, as with a question.

## Write or change one by hand

1. Find out what grasp sees: `grasp facts --path FILE` for a file that breaks the rule you have in mind.
2. Turn that into a question, and add to it until it finds what it should and nothing else.
3. Make it a rule. [FACTS.md](../FACTS.md#what-a-rule-file-must-define) says what a rule has to define. Its
   `scope` says what it looks at: a rule with nothing to look at fails the check, because it would never
   find anything.
4. Put code in `.grasp/fixtures/<rule>/bad-<case>/` and `good-<case>/`, and run `grasp test`.
5. Run `grasp check`. Fix what it finds, or accept it with `grasp baseline`.

What the templates write is meant to be changed like this. To also catch `os.system` where it is passed
on instead of called, as in `Thread(target=os.system)`, ask first:

```
grasp query 'arg(At, _, ref("os.system"))'
```

then add to `.grasp/shell.lp`, and add such code as `.grasp/fixtures/shell/bad-passed-on/`:

```
shell_call(T, At) :- arg(At, _, ref(T)), shell_target(T).
```
