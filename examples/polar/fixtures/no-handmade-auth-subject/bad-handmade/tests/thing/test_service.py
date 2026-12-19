import pytest

from polar.auth.models import AuthSubject


def test_a():
    assert AuthSubject(1, set(), None)
