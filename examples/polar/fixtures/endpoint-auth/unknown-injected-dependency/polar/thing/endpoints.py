from fastapi import APIRouter, Depends, FastAPI

from polar.backoffice.dependencies import get_admin
from polar.postgres import AsyncSession, get_db_session
from polar.thing import auth

router = APIRouter()


def build(dependency):
    @router.get("/")
    async def get(subject=Depends(dependency)): ...
