from shop.api import total


def test_total():
    sums = total([1, 2])
    assert sums == 3
