import pytest


def test_rejects_bad_input():
    with pytest.raises(ValueError):
        parse_config("")
    with pytest.raises(Exception, match="empty config"):
        parse_config("")
