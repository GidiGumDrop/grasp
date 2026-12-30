import pytest


def test_rejects_bad_input():
    with pytest.raises(Exception):
        parse_config("")
