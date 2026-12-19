import pytest


class TestThing:
    def test_total(self):
        total = 2 + 2
        assert total == 4

    def _test_name(self):
        assert "a".upper() == "B"
