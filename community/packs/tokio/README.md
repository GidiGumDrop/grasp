# tokio

| Rule | Finds |
|---|---|
| `tokio-no-block-on-in-async` | `block_on` called inside an `async fn` (directly or via a sync helper) in modules importing `tokio` |
| `tokio-no-unbounded-channel` | `tokio::sync::mpsc::unbounded_channel()` in application code |

`tokio-no-block-on-in-async` matches `block_on` calls inside modules that import `tokio`; a
`block_on` placed inside a `spawn_blocking` closure within an `async fn` may need to be moved to a
sync helper or accepted in the baseline.
