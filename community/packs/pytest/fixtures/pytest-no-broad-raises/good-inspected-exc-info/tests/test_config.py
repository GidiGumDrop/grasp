import pytest


def test_checks_bound_exception():
    with pytest.raises(Exception) as exc_info:
        parse_config("")
    assert "empty" in str(exc_info.value)
