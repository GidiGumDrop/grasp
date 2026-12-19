from fastapi import APIRouter, Depends, FastAPI

from polar.backoffice.dependencies import get_admin
from polar.postgres import AsyncSession, get_db_session
from polar.thing import auth

router = APIRouter()


@router.get("/")
async def get(): ...


protected = APIRouter(dependencies=[Depends(get_admin)])
protected.include_router(router)
app = FastAPI()
app.include_router(protected)
app.include_router(router)  # also reachable without the guard
