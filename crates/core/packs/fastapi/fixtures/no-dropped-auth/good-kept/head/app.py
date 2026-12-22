from fastapi import APIRouter, Depends

router = APIRouter()


def current_user(): ...


@router.get("/me")
def me(user=Depends(current_user)): ...
