# pytest

| Rule | Finds |
|---|---|
| `pytest-no-broad-raises` | `pytest.raises(Exception)` or `pytest.raises(BaseException)` without `match=` |
| `pytest-no-sleep-in-tests` | `time.sleep(...)` called directly inside a collected test function |

`pytest.raises(Exception, match="...")` and `with pytest.raises(Exception) as exc:` are allowed, as
is `pytest.raises(Exception, fn)` with a positional callable. Sleeps inside fixtures or helper
functions outside test bodies are not flagged by `pytest-no-sleep-in-tests`.
