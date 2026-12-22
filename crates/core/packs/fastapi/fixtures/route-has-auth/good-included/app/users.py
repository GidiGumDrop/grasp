from fastapi import APIRouter

router = APIRouter(prefix="/users")


@router.get("/")
async def list_users() -> list[str]:
    return []
