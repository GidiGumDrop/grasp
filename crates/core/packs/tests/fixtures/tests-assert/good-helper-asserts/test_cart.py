def check_total(xs, want):
    assert sum(xs) == want


def test_total():
    check_total([1, 2], 3)
