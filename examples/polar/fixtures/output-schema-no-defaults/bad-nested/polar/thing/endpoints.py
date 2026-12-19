from typing import Annotated

from fastapi import Depends, Query
from pydantic import Field

from polar.exceptions import PolarError, PolarRequestValidationError, ResourceNotFound
from polar.kit.pagination import ListResource
from polar.kit.schemas import Schema
from polar.kit.versioning import QuerySchema
from polar.openapi import APITag, destructive
from polar.routing import APIRouter
from polar.thing import auth

router = APIRouter(tags=[APITag.public, APITag.mcp])


class Params(QuerySchema):
    q: str | None = Field(None)


class ClosedError(PolarError):
    def __init__(self) -> None:
        super().__init__("closed", 409)


class VagueError(PolarError): ...


class MissingError(ResourceNotFound):
    def __init__(self) -> None:
        super().__init__("gone")


class Inner(Schema):
    n: int = 0


class Out(Schema):
    inner: Inner


@router.get("/", response_model=ListResource[Out])
async def handle(auth_subject: auth.ThingRead):
    ...
