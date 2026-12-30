# tokio

| Rule | Finds |
|---|---|
| `tokio-no-block-on-in-async` | `block_on` called inside an `async fn` (directly or via a sync helper) in modules importing `tokio` |
| `tokio-no-unbounded-channel` | `tokio::sync::mpsc::unbounded_channel()` in application code |

`tokio-no-block-on-in-async` matches `block_on` calls inside modules that import `tokio`. Because
closures inherit their enclosing function's owner, a `block_on` inside a `spawn_blocking` closure
within an `async fn` is still flagged and can be accepted in the baseline.
