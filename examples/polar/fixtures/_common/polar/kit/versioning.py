import typing

from .schemas import Schema

T = typing.TypeVar("T")
Omissible: typing.TypeAlias = typing.Annotated[T, None]


class QuerySchema(Schema): ...
