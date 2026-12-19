import pytest


class TestThing:
    def test_total(self):
        total = 2 + 2
        assert total == 4

    def test_name(self):
        assert "a".upper() == "A"

    def test_more(self):
        assert 1 == 1 + 0
