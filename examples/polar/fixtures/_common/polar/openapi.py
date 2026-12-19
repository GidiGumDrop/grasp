from enum import Enum


class APITag(Enum):
    public = 1
    private = 2
    mcp = 3
    cli = 4


def destructive(): ...


def open_world(): ...
