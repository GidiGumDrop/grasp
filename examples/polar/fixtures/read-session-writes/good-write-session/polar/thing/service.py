from polar.kit.repository.base import RepositoryBase
from polar.postgres import AsyncReadSession, AsyncSession


class ThingRepository(RepositoryBase[int]): ...


async def f(session: AsyncSession, x):
    session.add(x)
