import pytest

from polar.auth.models import AuthSubject


@pytest.mark.auth
def test_a(auth_subject: AuthSubject[int]):
    assert auth_subject
