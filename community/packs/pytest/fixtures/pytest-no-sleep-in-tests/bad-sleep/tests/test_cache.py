import time


def test_expires_cache():
    time.sleep(1.5)
    assert cache_empty()
