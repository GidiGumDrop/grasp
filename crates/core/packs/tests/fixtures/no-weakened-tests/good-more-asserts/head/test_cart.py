from cart import total


def test_total():
    assert total([1, 2]) == 3
    assert total([]) == 0
    assert total([5]) == 5
