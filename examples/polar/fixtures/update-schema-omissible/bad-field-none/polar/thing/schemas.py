from enum import Enum
from typing import Literal

from pydantic import UUID4, Field

from polar.kit.schemas import IDSchema, Schema
from polar.kit.versioning import Omissible


class Status(Enum):
    open = 1


class ThingUpdate(Schema):
    name: str | None = Field(None, description="x")
