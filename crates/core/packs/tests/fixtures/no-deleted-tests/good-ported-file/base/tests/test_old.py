from shop.cart import total


def test_total():
    assert total([1, 2]) == 3


def test_empty():
    assert total([]) == 0
