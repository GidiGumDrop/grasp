from sqlalchemy import select

from polar.kit.repository.base import RepositoryBase
from polar.postgres import AsyncSession


class ThingRepository(RepositoryBase[int]):
    async def get(self, db: AsyncSession | None, id: int): ...
