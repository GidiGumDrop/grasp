from sqlalchemy import select

from polar.kit.repository.base import RepositoryBase
from polar.postgres import AsyncSession


class ThingRepository(RepositoryBase[int]):
    async def all(self):
        return await self.session.execute(select(1))
