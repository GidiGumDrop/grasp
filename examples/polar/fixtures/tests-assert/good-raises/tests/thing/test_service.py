import pytest

from polar.auth.models import AuthSubject


def test_a():
    with pytest.raises(ValueError):
        int('x')
