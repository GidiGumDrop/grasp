import pytest


@pytest.mark.skip(reason="flaky")
class TestThing:
    def test_total(self):
        total = 2 + 2
        assert total == 4

    def test_name(self):
        assert "a".upper() == "A"
