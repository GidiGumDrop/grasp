from fastapi import APIRouter, Depends, FastAPI

from polar.backoffice.dependencies import get_admin
from polar.postgres import AsyncSession, get_db_session
from polar.thing import auth

router = APIRouter()


def guard(scope):
    async def dependency(subject: auth.ThingRead):
        return subject

    return dependency


@router.get("/")
async def get(subject=Depends(guard("read"))): ...
