def test_expires_cache(clock):
    clock.advance(2.0)
    assert cache_empty()
