# Learning rules from history

`grasp init` learns from the code as it is: what it already does without exception. `grasp learn
--history` learns from how the code changed: what a team keeps correcting. If three commits took
`requests.get` out and called `app.http.fetch` instead, the fourth `requests.get` is a matter of time.

```bash
grasp learn --history                              # suggest rules, write nothing
grasp learn --history --commits 500                # look further back (200 unless you say)
grasp learn --history --accept no-import-requests  # write one rule and its examples
grasp learn --history --accept all                 # write all that is suggested
```

`--accept` can be given more than once. It looks at the history again, so give it the same `--commits`.

## What it suggests

| Suggestion | The commits show | The rule finds |
|---|---|---|
| `no-requests-get` | functions that stopped calling X and call Y since | calls of X |
| `no-import-moment` | modules that import one package or module instead of another | imports of the old one |
| `no-db-execute`, allowed in `app.store` | calls that went to various functions of one module | calls outside of that module |
| `confined-...` | something taken out in many places and kept in up to three modules | it anywhere else |
| `requests-get-needs-timeout` | calls that got the same argument by name (Python) | calls without it |
| `no-builtins-breakpoint` | something taken out for good, with nothing in its place | calls of it |

If the module that came instead still does the old thing itself, as a wrapper does, it may go on.

A suggestion looks like this:

```
error[no-import-requests] Import app.http, not requests
  Allowed   in app.http
  Corrected 4 places in 3 commits
    9f31c02 Deals too 2 days ago
      app/deals.py:1
        - import requests
        + from app.http import fetch
    ...
  Backtest  finds every place above before its commit and none after; 1 commit did it again since the first; nothing breaks it today
```

## What counts as a correction

grasp compares each commit on the first-parent line with the one before, by what calls and imports
resolve to and not by their text. A place counts when all of this holds:

- Its function (or module, for imports and code outside of functions) is there before and after.
- That function no longer does the old thing at all, and no other function of its module took it over:
  moving code into a helper is no correction.
- The call was not merely lost from sight: a function that still makes the same call, or one of that
  name that grasp cannot resolve, does not count, whatever it resolves to now.
- The file is code, not a test, an example or generated, and no `exclude` of your rules covers it.

A rule needs at least 3 such places in 2 commits that agree on what came instead: the same
replacement in at least 60% of the places. Without a replacement it needs 3 commits. One large
migration in one commit is not enough, however many places it touched.

Nothing is suggested for a function of your own that is gone, nor for a parameter that every call has to
pass: that code fails already.

## The backtest

Before a rule is shown, grasp makes a good and a bad example for it and runs the rule on both, and then
runs it on every commit looked at:

- It has to find each place in the commit before the correction, and no longer in the correction
  itself. Places it does not see are dropped from the evidence, and what is left has to be enough.
- What it finds today may be at most half of what was corrected. Where more is left, the old way
  is still a way to do it. This is also what sorts out changes that went back and forth. If nothing
  came instead, calls of anything with that name count as left.
- Commits that did it again after the first correction are counted. Those are the ones the rule would
  have stopped.

The backtest uses the commits that the rule was learned from. It shows that the rule sees what was
corrected and fits the code of today, not how it will do on code yet to come.

A rule is an `error` if it says what to do instead and nothing breaks it today. Otherwise it only warns:
make it an error once what is left is gone, or accept what is left with `grasp baseline`.

## What `--accept` writes

Rules go into the `.grasp/` that is there; without one, run `grasp init` first.

```
.grasp/corrections/no-import-requests.lp                    the commits that speak for it, and the rule
.grasp/fixtures/no-import-requests/good-learned/...         code that keeps it
.grasp/fixtures/no-import-requests/bad-learned/...          code that breaks it
```

The rule and its examples are first tried together with the rules you have. If any of those asked for
does not work, nothing is written, and no file is ever overwritten. A rule file needs no other file,
so it can be changed, moved or deleted on its own. A rule that is there already is not suggested again,
also when `off("rule")` turns it off.

Then run `grasp test` and `grasp check`. The titles of commits are quoted in comments only, never in what
`grasp spec` tells an agent.

## What it cannot see

- Calls grasp cannot resolve, other than those on a global such as `console.log`.
- Changes within a line that keep its calls: other values for an argument, an operator, a type.
- Corrections squashed into one commit, or made in review before anything was merged.
- Whether a correction was right. The evidence is there to be read before you accept.

Like a check, a run keeps what it can reuse in the cache directory while it lasts, and removes it at
the end.
