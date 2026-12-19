import pytest


class TestThing:
    def test_total(self):
        total = 2 + 2
        assert total

    def test_name(self):
        assert "a".upper() == "A"
