import pytest

from polar.auth.models import AuthSubject


def check(x):
    assert x == 2


def test_a():
    check(1 + 1)
