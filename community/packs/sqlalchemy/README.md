# sqlalchemy

| Rule | Finds |
|---|---|
| `sqlalchemy-no-raw-text-from-values` | `sqlalchemy.text(...)` given an f-string, `%` or `+` expression instead of bind parameters |
| `sqlalchemy-no-echo-enabled` | `create_engine(..., echo=True)` or `create_async_engine(..., echo=True)` in application code |

SQL built in a separate variable before calling `text(query)` is not flagged. `echo=True` driven
by a config variable (like `echo=debug`) is allowed.
