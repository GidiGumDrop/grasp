from fastapi import APIRouter, Depends, FastAPI

from app.deps import get_admin, require_login
from app.reports import router as reports
from app.users import router as users

app = FastAPI()
protected = APIRouter(dependencies=[Depends(get_admin)])
protected.include_router(users)
app.include_router(protected)
app.include_router(reports, dependencies=[Depends(require_login)])
