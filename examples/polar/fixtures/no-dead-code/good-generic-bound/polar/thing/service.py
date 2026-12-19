from typing import Protocol


class HasId(Protocol): ...


class Box[T: HasId]: ...


X = Box()
