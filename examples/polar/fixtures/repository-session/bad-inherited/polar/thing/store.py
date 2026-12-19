from sqlalchemy import select

from polar.kit.repository.base import RepositoryBase
from polar.postgres import AsyncSession


class Base(RepositoryBase[int]):
    ...


class Store(Base):
    async def get(self, db: "AsyncSession"): ...
