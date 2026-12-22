# requests

| Rule | Finds |
|---|---|
| `requests-has-timeout` | `requests.get` and the like, and calls on a `Session`, without `timeout=` |

A call that passes `**options` on is left alone: the timeout may be in there. A session whose adapter
sets a timeout is not told apart from one without. For those, use `off("requests-has-timeout").` or
accept them in the baseline.
