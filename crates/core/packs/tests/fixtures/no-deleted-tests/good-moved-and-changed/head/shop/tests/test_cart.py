from shop.cart import make, total


def test_total():
    assert total([1, 2]) == 3
    assert total(make()) == 0
