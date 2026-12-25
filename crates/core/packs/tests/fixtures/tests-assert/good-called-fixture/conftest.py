import pytest


@pytest.fixture
def totals_to():
    def check(xs, want):
        assert sum(xs) == want

    return check
