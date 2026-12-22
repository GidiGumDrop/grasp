from cart import total


def test_sum():
    assert total([1, 2]) == 3
    assert total([]) == 0
