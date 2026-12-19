import pytest

pytestmark = [pytest.mark.skip]


class TestThing:
    def test_total(self):
        total = 2 + 2
        assert total == 4

    def test_name(self):
        assert "a".upper() == "A"
